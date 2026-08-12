# Maze Wars Multiplayer FPS

## Overview

Maze Wars is a server-authoritative multiplayer first-person maze game written
in Rust. A headless UDP server simulates movement and combat, while a Macroquad
client renders a 3D maze, remote players, a weapon view model, HUD, minimap, and
scoreboard.

## Implemented Features

- A 60 Hz authoritative server simulation with snapshots every three ticks
  (20 snapshots per second).
- Up to 24 simultaneous players, with source-address-bound session tokens and a
  five-second inactive-player timeout.
- Versioned, Postcard-encoded UDP packets capped at 1,200 bytes.
- Validated usernames containing 1-16 ASCII letters, digits, `-`, or `_`.
- Three deterministic connected mazes: `37x37`, `53x53`, and `69x69`.
- Server-owned collision, position, input acknowledgement, score, death, and
  respawn state.
- Hitscan combat with a 300 ms fire cooldown, 12-unit range, 3D player hitboxes,
  wall occlusion, and a two-second respawn delay.
- Client-side movement prediction and reconciliation for the local player.
- Position and angle interpolation for remote players.
- Mouse look, keyboard movement and turning, firing, fullscreen mode, hitbox
  visualization, hit markers, connection warnings, and a live FPS display.
- A full-maze minimap and score-sorted scoreboard.
- Headless load-test clients and an environment-driven graphical movement/FPS
  check.

## Architecture

This repository is a Cargo workspace with three crates:

- `maze-shared` defines deterministic maze generation, collision and movement
  rules, protocol types, serialization, packet limits, and level metadata.
- `maze-server` runs the UDP event/simulation loop, authenticates sessions,
  applies inputs, resolves shots, and emits snapshots.
- `maze-client` prompts for connection details, manages UDP networking and
  prediction, and renders the game with Macroquad.

The client sends input sequence numbers. Each per-client snapshot acknowledges
the latest accepted input, allowing the client to discard acknowledged inputs
and replay only pending ones over the authoritative position.

## Prerequisites

- A current stable Rust toolchain with Cargo.
- A graphical desktop supported by Macroquad for `maze-client`.
- UDP connectivity between clients and the server. Remote clients require the
  selected UDP port, `34254` by default, to be allowed by the host firewall.

The server and headless load test do not require a graphical environment.

## Build

Build all workspace crates in release mode:

```sh
cargo build --workspace --release
```

The principal executables are `target/release/maze-server` and
`target/release/maze-client`.

## Run

Start a server on all IPv4 interfaces:

```sh
cargo run --release -p maze-server -- --bind 0.0.0.0:34254 --level 1
```

Server options:

| Option | Default | Valid values |
| --- | --- | --- |
| `--bind <address>` | `0.0.0.0:34254` | Any parseable socket address |
| `--level <id>` | `1` | `1`, `2`, or `3` |

Start a graphical client in another terminal:

```sh
cargo run --release -p maze-client
```

The client asks for an explicit socket address and username before opening its
window:

```text
Server address (IP:port, local: 127.0.0.1:34254): 127.0.0.1:34254
Username: player1
Joining 127.0.0.1:34254...
```

For LAN play, use the server machine's LAN address instead of `127.0.0.1`. The
server prints a detected LAN endpoint when possible. Each client must use a
different username.

## Controls

| Input | Action |
| --- | --- |
| `W` / `S` | Move forward / backward |
| `A` / `D` | Strafe left / right |
| Mouse or touchpad | Look horizontally and vertically |
| `Q` / `E` | Turn left / right |
| `Space` or left mouse button | Fire |
| `H` | Hold to display remote-player hitboxes |
| `Tab` | Hold to display the scoreboard |
| `F11` | Toggle fullscreen |
| `Escape` | Send a leave packet and quit |

## Load Test

With a server already running, connect 12 headless clients for 180 seconds:

```sh
cargo run --release -p maze-server --example load-test -- \
  --server 127.0.0.1:34254 --clients 12 --seconds 180
```

The tool sends movement and fire inputs and fails if any joined client receives
no snapshots. `--server`, `--clients`, and `--seconds` are configurable.

## Automated Graphical Check

With a server running, launch the client with:

```sh
MAZE_SCREENSHOT_BEFORE=/tmp/maze-before.png \
MAZE_SCREENSHOT=/tmp/maze-after.png \
MAZE_MIN_FPS=50 \
cargo run --release -p maze-client
```

After joining, the client captures a baseline, moves forward while turning for
two seconds, captures the final frame, and verifies at least `0.25` world units
of movement, `0.25` radians of rotation, and the requested average frame rate.
Set `MAZE_EXPECT_PLAYERS=2` when coordinating two graphical clients; each client
must use unique screenshot paths. Automation is enabled only when
`MAZE_SCREENSHOT_BEFORE` is present, and `MAZE_SCREENSHOT` is then required.

## Quality Checks

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --release
```

## Project Structure

```text
.
|-- Cargo.toml
|-- Cargo.lock
`-- crates/
    |-- shared/
    |   `-- src/        # maze, movement, and wire protocol
    |-- server/
    |   |-- src/        # authoritative server and CLI
    |   `-- examples/   # load-test client
    `-- client/
        `-- src/        # networking, prediction, game loop, and rendering
```
