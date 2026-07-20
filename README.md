# Maze Wars Multiplayer FPS

A server-authoritative multiplayer maze game written in Rust. The client uses a
retro black-and-green wireframe style inspired by the original Maze Wars, while
UDP carries gameplay between independently running clients and the central
server.

## Requirements

- Rust stable toolchain
- A desktop environment with OpenGL support for the graphical client
- UDP port `34254` allowed through the host firewall for remote play

## Run

Start a server listening on all network interfaces:

```console
cargo run --release -p maze-server -- --bind 0.0.0.0:34254 --level 1
```

`--level` accepts `1`, `2`, or `3`. Each larger level has more dead ends and a
larger world. Clients must reconnect after changing the server level.

Start the client from another terminal:

```console
cargo run --release
Server address (IP:port): 127.0.0.1:34254
Username: player1
Joining 127.0.0.1:34254...
```

For another machine on the same Wi-Fi, replace `127.0.0.1` with the LAN address
printed by the server. The server deliberately binds `0.0.0.0`, not only
localhost. If clients cannot connect, allow UDP port `34254` through the server
machine's firewall.

## Controls

| Input | Action |
| --- | --- |
| `W` / `S` | Move forward / backward |
| `A` / `D` | Strafe left / right |
| Mouse or touchpad | Look horizontally and vertically |
| `Q` / `E` | Turn fallback |
| `Space`, left mouse | Fire |
| `H` | Hold to show player hitboxes |
| `Tab` | Hold scoreboard |
| `F11` | Toggle fullscreen |
| `Escape` | Leave and quit |

Hits are calculated by the server. Walls block shots, a successful hit adds to
the shooter's score, and the defeated player respawns after two seconds.

On GNOME, touchpad motion may be intentionally disabled while a keyboard key is
held. If mouse-look works but touchpad-look stops while pressing `W/A/S/D`, use:

```console
gsettings set org.gnome.desktop.peripherals.touchpad disable-while-typing false
```

Restore the desktop default with the same command ending in `true`.

## Two-Player Combat Test

Start one server, then launch the client command in two separate terminals and
join with different usernames:

```console
cargo run --release -p maze-server
cargo run --release
```

Both clients can use `127.0.0.1:34254` on the same machine. Hold `H` to display
the exact server hitbox around the other player. A successful shot shows a red
hit marker, increments the shooter's kills, eliminates the target, and the
target respawns after two seconds. Shots above, below, or blocked by walls miss.

## Architecture

- `maze-shared`: versioned packet types, deterministic levels, collision, and movement rules
- `maze-server`: headless 60 Hz authoritative simulation and 20 Hz snapshots
- `maze-client`: Macroquad renderer, input, prediction, reconciliation, and interpolation

The server accepts 24 simultaneous players. Sessions are tied to their source
address; positions, collisions, hits, cooldowns, scores, and respawns are never
trusted to clients. Packets are bounded to 1,200 bytes to avoid fragmentation.

## Multiplayer Load Test

With a server already running, connect 12 headless clients for the three-minute
audit soak test:

```console
cargo run --release -p maze-server --example load-test -- \
  --server 127.0.0.1:34254 --clients 12 --seconds 180
```

Use a shorter run while developing by passing `--seconds 10`.

## Automated Graphical Check

The client can verify movement, camera updates, and frame rate without synthetic
desktop input. Start a release server, then run:

```console
MAZE_SCREENSHOT_BEFORE=/tmp/maze-before.png \
MAZE_SCREENSHOT=/tmp/maze-after.png \
MAZE_MIN_FPS=50 \
cargo run --release
```

After joining, the client captures a baseline, drives forward while turning for two seconds,
and exits successfully only if it moved at least 0.25 world units, turned the
camera at least 0.25 radians, and maintained the requested average FPS. The two
PNGs provide direct evidence that both the first-person camera and minimap
updated.

To check multiple graphical clients, launch two copies with
`MAZE_EXPECT_PLAYERS=2` and unique screenshot paths. Their timed checks begin
only after both players appear in a server snapshot. Normal clients ignore
these environment variables unless `MAZE_SCREENSHOT_BEFORE` is set.

## Quality Checks

```console
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --release
```

## Audit Checklist

- The server and client build without warnings using the commands above.
- The client asks for the server address and username before opening its window.
- The HUD displays a render-frame rolling FPS average.
- The minimap displays the whole level, the local direction, and active opponents.
- First-person camera and minimap positions react immediately to movement.
- The three levels increase from 37x37 to 53x53 to 69x69 and are tested to have
  strictly increasing dead-end counts.
- The server listens on arbitrary interfaces and supports more than 10 clients.
- The supplied load tool verifies that every connected client receives snapshots.

For the FPS audit, use a release build. FPS depends on graphics hardware and the
desktop compositor, but static maze geometry is cached and networking never
blocks the render loop.
