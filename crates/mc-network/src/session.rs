//! PLAY-state handoff: once `S02PacketLoginSuccess` is flushed the connection
//! is split into a reader task and a writer task, and the server receives a
//! [`NewPlayerSession`] with channels to both.

use std::net::SocketAddr;

use mc_core::GameProfile;
use mc_core::chat::ChatComponent;
use mc_protocol::packets::play::{PlayClientbound, clientbound};
use mc_protocol::{Clientbound, Serverbound};
use tokio::sync::{mpsc, oneshot};
use tracing::debug;

use crate::transport::{ReadSide, Transport, WriteSide};

/// Something the client did, delivered to the server's tick loop in order.
#[derive(Debug, Clone, PartialEq)]
pub enum InboundEvent {
    /// A decoded PLAY packet.
    Packet(mc_protocol::packets::play::PlayServerbound),
    /// The connection ended (`INetHandler.onDisconnect(reason)`); always the
    /// last event.
    Disconnected(ChatComponent),
}

/// Commands for the writer task.
#[derive(Debug)]
enum Outbound {
    Packet(Box<PlayClientbound>),
    Disconnect(ChatComponent),
}

/// Cheap, cloneable handle the server uses to talk to one player.
#[derive(Debug, Clone)]
pub struct PlayConnection {
    tx: mpsc::UnboundedSender<Outbound>,
    addr: SocketAddr,
}

impl PlayConnection {
    /// Queues a packet (`scheduleOutboundPacket`). Returns `false` once the
    /// connection is closed. Packets sent in one tick are coalesced into one
    /// socket write.
    pub fn send(&self, packet: impl Into<PlayClientbound>) -> bool {
        self.tx
            .send(Outbound::Packet(Box::new(packet.into())))
            .is_ok()
    }

    /// `kickPlayerFromServer`: sends `S40PacketDisconnect(reason)` after
    /// everything already queued, then closes the connection. The reader
    /// reports `reason` as the final [`InboundEvent::Disconnected`].
    pub fn disconnect(&self, reason: ChatComponent) {
        let _ = self.tx.send(Outbound::Disconnect(reason));
    }

    /// `isChannelOpen()`.
    #[must_use]
    pub fn is_open(&self) -> bool {
        !self.tx.is_closed()
    }

    /// Remote socket address.
    #[must_use]
    pub fn remote_addr(&self) -> SocketAddr {
        self.addr
    }
}

/// A player who finished logging in, handed to the server.
#[derive(Debug)]
pub struct NewPlayerSession {
    /// Resolved profile (online: from the session server; offline: MD5 UUID).
    pub profile: GameProfile,
    /// Remote address.
    pub remote_addr: SocketAddr,
    /// Inbound packets in arrival order, ending with `Disconnected`.
    pub inbound: mpsc::Receiver<InboundEvent>,
    /// Outbound handle.
    pub connection: PlayConnection,
}

/// Splits a logged-in transport into reader/writer tasks.
pub(crate) fn spawn_play(
    transport: Transport,
    profile: GameProfile,
    inbound_capacity: usize,
) -> NewPlayerSession {
    let Transport { read, write, addr } = transport;
    let (in_tx, in_rx) = mpsc::channel(inbound_capacity.max(1));
    let (out_tx, out_rx) = mpsc::unbounded_channel();
    let (closed_tx, closed_rx) = oneshot::channel();
    tokio::spawn(write_loop(write, out_rx, closed_tx));
    tokio::spawn(read_loop(read, in_tx, closed_rx, addr));
    NewPlayerSession {
        profile,
        remote_addr: addr,
        inbound: in_rx,
        connection: PlayConnection { tx: out_tx, addr },
    }
}

/// Largest batch of queued packets encoded before a socket write.
const MAX_COALESCED_BYTES: usize = 1024 * 1024;

async fn write_loop(
    mut write: WriteSide,
    mut rx: mpsc::UnboundedReceiver<Outbound>,
    closed: oneshot::Sender<ChatComponent>,
) {
    let reason = loop {
        let Some(first) = rx.recv().await else {
            // Every handle dropped: the server forgot this player.
            break ChatComponent::text("Disconnected");
        };
        // Coalesce whatever else is already queued into one write.
        let mut next = Some(first);
        let mut kick = None;
        while let Some(cmd) = next {
            match cmd {
                Outbound::Packet(p) => {
                    if let Err(e) = write.queue(&Clientbound::Play(*p)) {
                        debug!("failed to encode packet: {e}");
                        kick = Some(e.reason());
                        break;
                    }
                }
                Outbound::Disconnect(reason) => {
                    let packet = Clientbound::Play(
                        clientbound::Disconnect {
                            reason: reason.clone(),
                        }
                        .into(),
                    );
                    let _ = write.queue(&packet);
                    kick = Some(reason);
                    break;
                }
            }
            // Bound one write so a backlog is flushed in steps.
            next = if write.pending() < MAX_COALESCED_BYTES {
                rx.try_recv().ok()
            } else {
                None
            };
        }
        if let Err(e) = write.flush().await {
            break kick.unwrap_or_else(|| e.reason());
        }
        if let Some(reason) = kick {
            break reason;
        }
    };
    write.shutdown().await;
    rx.close();
    let _ = closed.send(reason);
}

async fn read_loop(
    mut read: ReadSide,
    tx: mpsc::Sender<InboundEvent>,
    mut closed: oneshot::Receiver<ChatComponent>,
    addr: SocketAddr,
) {
    let reason = loop {
        tokio::select! {
            biased;
            reason = &mut closed => {
                break reason.unwrap_or_else(|_| ChatComponent::text("Disconnected"));
            }
            packet = read.read_packet() => match packet {
                Ok(Serverbound::Play(p)) => {
                    // Backpressure: wait for room, but still honour a kick.
                    tokio::select! {
                        biased;
                        reason = &mut closed => {
                            break reason.unwrap_or_else(|_| ChatComponent::text("Disconnected"));
                        }
                        sent = tx.send(InboundEvent::Packet(p)) => {
                            if sent.is_err() {
                                // The server dropped the receiver; nobody is listening.
                                return;
                            }
                        }
                    }
                }
                Ok(_) => unreachable!("PLAY-state decoding only yields PLAY packets"),
                Err(e) => {
                    debug!("{addr} lost connection: {e}");
                    break e.reason();
                }
            }
        }
    };
    let _ = tx.send(InboundEvent::Disconnected(reason)).await;
}
