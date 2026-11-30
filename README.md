# Minecraft 1.7.10 server core in Rust

A from-scratch rewrite of the Minecraft 1.7.10 server (protocol `5`) aiming
for behavioural parity with vanilla and wire compatibility with unmodified
1.7.10 clients. The specification lives in
[`docs/rust-migration/`](docs/rust-migration/00_Index.md); progress is
tracked in the [migration checklist](docs/rust-migration/06_Migration_Checklist.md).

## Status: Phase A (vertical slice)

A vanilla 1.7.10 client can ping the server, log in (offline or online
mode), spawn on a superflat world and walk around. Not yet implemented:
saving, block interaction, inventories, entities, chat and commands
(Phase B).

## Running the server

Requires Rust 1.85+.

```sh
cargo run --release -p mc-server -- nogui --universe ./server --port 25565
```

- `--universe <dir>`: server directory. `server.properties` is read from
  here and created with vanilla defaults (missing keys are added) on first
  start. An optional 64x64 `server-icon.png` is shown in the server list.
- `--port <port>`: overrides `server-port`.
- `--world <name>`: overrides `level-name`.
- `nogui`: accepted for compatibility with vanilla launch scripts.

Useful `server.properties` keys in Phase A: `server-ip`, `server-port`,
`online-mode`, `motd`, `max-players`, `view-distance`, `gamemode`,
`difficulty`, `hardcore`, `spawn-protection`.

Stop the server with `Ctrl+C` (or `SIGTERM` on Unix): it stops accepting
connections and kicks everyone with "Server closed".

Logging uses `RUST_LOG` (default `info`), e.g. `RUST_LOG=debug`.

### Connecting with a vanilla client

1. In the launcher, create an installation for release **1.7.10**.
2. Multiplayer -> Add Server -> `localhost` (or `host:port`).
3. With `online-mode=true` you need a genuine account; for local testing
   set `online-mode=false` and use any name.

## Development

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Parity tests compare against vectors generated from the vanilla classes;
see [`tools/golden-java/README.md`](tools/golden-java/README.md).
