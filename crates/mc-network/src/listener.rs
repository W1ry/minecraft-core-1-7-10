//! `NetworkSystem.addLanEndpoint`: the TCP listener.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;

use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tracing::{debug, warn};

use crate::context::NetworkContext;
use crate::handlers::serve_connection;

/// A bound listener accepting connections in the background.
#[derive(Debug)]
pub struct NetworkSystem {
    local_addr: SocketAddr,
    shutdown: watch::Sender<bool>,
    accept_task: JoinHandle<()>,
}

impl NetworkSystem {
    /// Binds `addr` and starts accepting. Each connection runs in its own task.
    pub async fn bind(addr: SocketAddr, ctx: Arc<NetworkContext>) -> io::Result<Self> {
        let listener = TcpListener::bind(addr).await?;
        let local_addr = listener.local_addr()?;
        let (shutdown, mut stop) = watch::channel(false);
        let accept_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = stop.changed() => break,
                    accepted = listener.accept() => match accepted {
                        Ok((stream, peer)) => {
                            configure(&stream);
                            tokio::spawn(serve_connection(stream, peer, Arc::clone(&ctx)));
                        }
                        // Transient accept failures (e.g. EMFILE) must not stop the server.
                        Err(e) => warn!("failed to accept connection: {e}"),
                    },
                }
            }
            debug!("listener on {local_addr} stopped");
        });
        Ok(Self {
            local_addr,
            shutdown,
            accept_task,
        })
    }

    /// The bound address (useful with port `0`).
    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// `terminateEndpoints`: stops accepting new connections. Existing
    /// connections keep running until the server disconnects them.
    pub async fn shutdown(self) {
        let _ = self.shutdown.send(true);
        let _ = self.accept_task.await;
    }
}

/// Socket options from `NetworkSystem`'s channel initializer; failures are
/// ignored exactly like the `ChannelException` catch blocks there.
fn configure(stream: &TcpStream) {
    let sock = socket2::SockRef::from(stream);
    let _ = sock.set_tos_v4(24);
    let _ = stream.set_nodelay(false);
}
