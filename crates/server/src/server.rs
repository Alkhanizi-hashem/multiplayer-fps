use maze_shared::{
    apply_movement, decode_client, encode_server, normalize_angle, protocol::valid_username,
    ClientPacket, Maze, PlayerState, Position, RejectReason, ServerPacket, Snapshot,
    MAX_PACKET_SIZE, MAX_PLAYERS, PROTOCOL_VERSION,
};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const TICK_RATE: u32 = 60;
pub const SNAPSHOT_INTERVAL_TICKS: u32 = 3;
pub const PLAYER_TIMEOUT: Duration = Duration::from_secs(5);
pub const RESPAWN_DELAY: Duration = Duration::from_secs(2);
pub const FIRE_COOLDOWN: Duration = Duration::from_millis(300);
pub const FIRE_RANGE: f32 = 12.0;
pub const HITBOX_HALF_WIDTH: f32 = 0.3;
pub const HITBOX_HEIGHT: f32 = 1.75;
pub const EYE_HEIGHT: f32 = 1.62;

const TICK_DURATION: Duration = Duration::from_nanos(1_000_000_000 / TICK_RATE as u64);
const MAX_CATCH_UP_TICKS: usize = 5;
const MAX_PACKETS_PER_LOOP: usize = 512;
static SESSION_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Default)]
struct InputState {
    sequence: Option<u32>,
    forward: i8,
    strafe: i8,
    fire: bool,
}

#[derive(Debug)]
pub struct Player {
    pub id: u32,
    pub username: String,
    pub position: Position,
    pub angle: f32,
    pub pitch: f32,
    pub score: u16,
    pub deaths: u16,
    pub alive: bool,
    pub session: u64,
    pub address: SocketAddr,
    input: InputState,
    last_seen: Instant,
    last_fire: Option<Instant>,
    died_at: Option<Instant>,
    spawn_slot: usize,
}

impl Player {
    pub fn acknowledged_input(&self) -> u32 {
        self.input.sequence.unwrap_or(0)
    }
}

pub struct Server {
    pub level: u8,
    pub tick: u32,
    pub maze: Maze,
    players: HashMap<u32, Player>,
    sessions: HashMap<u64, u32>,
    addresses: HashMap<SocketAddr, u32>,
    next_player_id: u32,
}

impl Server {
    pub fn new(level: u8) -> Option<Self> {
        Some(Self {
            level,
            tick: 0,
            maze: Maze::for_level(level)?,
            players: HashMap::new(),
            sessions: HashMap::new(),
            addresses: HashMap::new(),
            next_player_id: 1,
        })
    }

    pub fn player_count(&self) -> usize {
        self.players.len()
    }

    pub fn player(&self, id: u32) -> Option<&Player> {
        self.players.get(&id)
    }

    pub fn player_mut(&mut self, id: u32) -> Option<&mut Player> {
        self.players.get_mut(&id)
    }

    pub fn handle_packet(
        &mut self,
        address: SocketAddr,
        packet: ClientPacket,
        now: Instant,
    ) -> Option<ServerPacket> {
        match packet {
            ClientPacket::Join { version, username } => {
                Some(self.handle_join(address, version, username, now))
            }
            ClientPacket::Input {
                session,
                sequence,
                forward,
                strafe,
                angle,
                pitch,
                fire,
            } => {
                if !(-1..=1).contains(&forward)
                    || !(-1..=1).contains(&strafe)
                    || !angle.is_finite()
                    || !pitch.is_finite()
                    || !(-1.35..=1.35).contains(&pitch)
                {
                    return None;
                }
                let player = self.authenticated_player_mut(address, session)?;
                player.last_seen = now;
                if player
                    .input
                    .sequence
                    .is_none_or(|previous| sequence_is_newer(sequence, previous))
                {
                    player.input = InputState {
                        sequence: Some(sequence),
                        forward,
                        strafe,
                        fire,
                    };
                    player.angle = normalize_angle(angle);
                    player.pitch = pitch;
                }
                None
            }
            ClientPacket::Ping {
                session,
                client_time,
            } => {
                let player = self.authenticated_player_mut(address, session)?;
                player.last_seen = now;
                Some(ServerPacket::Pong { client_time })
            }
            ClientPacket::Leave { session } => {
                let player_id = self.authenticated_player_id(address, session)?;
                self.remove_player(player_id);
                None
            }
        }
    }

    pub fn advance_tick(&mut self, now: Instant) {
        let timed_out: Vec<_> = self
            .players
            .iter()
            .filter_map(|(&id, player)| {
                (now.saturating_duration_since(player.last_seen) >= PLAYER_TIMEOUT).then_some(id)
            })
            .collect();
        for id in timed_out {
            self.remove_player(id);
        }

        for player in self.players.values_mut() {
            if !player.alive
                && player
                    .died_at
                    .is_some_and(|died_at| now.saturating_duration_since(died_at) >= RESPAWN_DELAY)
            {
                player.alive = true;
                player.position = self.maze.spawn_position(player.spawn_slot);
                player.angle = self.maze.spawn_angle(player.spawn_slot);
                player.pitch = 0.0;
                player.died_at = None;
            }
            if player.alive {
                apply_movement(
                    &self.maze,
                    &mut player.position,
                    &mut player.angle,
                    player.input.forward,
                    player.input.strafe,
                    0.0,
                    1.0 / TICK_RATE as f32,
                );
            }
        }

        let shooters: Vec<_> = self
            .players
            .iter_mut()
            .filter_map(|(&id, player)| {
                let requested = std::mem::take(&mut player.input.fire);
                (requested && player.alive).then_some(id)
            })
            .collect();
        for shooter_id in shooters {
            self.fire(shooter_id, now);
        }
        self.tick = self.tick.wrapping_add(1);
    }

    pub fn snapshot_for(&self, player_id: u32) -> Option<ServerPacket> {
        let acknowledged_input = self.players.get(&player_id)?.acknowledged_input();
        let mut players: Vec<_> = self.players.values().map(player_state).collect();
        players.sort_unstable_by_key(|player| player.id);
        Some(ServerPacket::Snapshot(Snapshot {
            server_tick: self.tick,
            acknowledged_input,
            players,
        }))
    }

    fn handle_join(
        &mut self,
        address: SocketAddr,
        version: u16,
        username: String,
        now: Instant,
    ) -> ServerPacket {
        if version != PROTOCOL_VERSION {
            return rejected(RejectReason::VersionMismatch);
        }
        if !valid_username(&username) {
            return rejected(RejectReason::InvalidUsername);
        }
        if let Some(&id) = self.addresses.get(&address) {
            if let Some(player) = self.players.get_mut(&id) {
                if player.username == username {
                    player.last_seen = now;
                    return accepted(player, self.level, self.tick);
                }
            }
            return rejected(RejectReason::NameInUse);
        }
        if self
            .players
            .values()
            .any(|player| player.username == username)
        {
            return rejected(RejectReason::NameInUse);
        }
        if self.players.len() >= MAX_PLAYERS {
            return rejected(RejectReason::ServerFull);
        }

        let id = self.allocate_player_id();
        let session = self.generate_session(address);
        let spawn_slot = self.players.len();
        let player = Player {
            id,
            username,
            position: self.maze.spawn_position(spawn_slot),
            angle: self.maze.spawn_angle(spawn_slot),
            pitch: 0.0,
            score: 0,
            deaths: 0,
            alive: true,
            session,
            address,
            input: InputState::default(),
            last_seen: now,
            last_fire: None,
            died_at: None,
            spawn_slot,
        };
        let response = accepted(&player, self.level, self.tick);
        self.sessions.insert(session, id);
        self.addresses.insert(address, id);
        self.players.insert(id, player);
        response
    }

    fn authenticated_player_id(&self, address: SocketAddr, session: u64) -> Option<u32> {
        let id = *self.sessions.get(&session)?;
        let player = self.players.get(&id)?;
        (player.address == address).then_some(id)
    }

    fn authenticated_player_mut(
        &mut self,
        address: SocketAddr,
        session: u64,
    ) -> Option<&mut Player> {
        let id = self.authenticated_player_id(address, session)?;
        self.players.get_mut(&id)
    }

    fn remove_player(&mut self, id: u32) {
        if let Some(player) = self.players.remove(&id) {
            self.sessions.remove(&player.session);
            self.addresses.remove(&player.address);
        }
    }

    fn allocate_player_id(&mut self) -> u32 {
        loop {
            let id = self.next_player_id;
            self.next_player_id = self.next_player_id.wrapping_add(1).max(1);
            if !self.players.contains_key(&id) {
                return id;
            }
        }
    }

    fn generate_session(&self, address: SocketAddr) -> u64 {
        let mut address_hasher = std::collections::hash_map::DefaultHasher::new();
        address.hash(&mut address_hasher);
        let address_bits = address_hasher.finish();
        loop {
            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64;
            let counter = SESSION_COUNTER.fetch_add(1, Ordering::Relaxed);
            let session = mix64(time ^ address_bits.rotate_left(17) ^ counter.rotate_left(37));
            if session != 0 && !self.sessions.contains_key(&session) {
                return session;
            }
        }
    }

    fn fire(&mut self, shooter_id: u32, now: Instant) {
        let Some(shooter) = self.players.get(&shooter_id) else {
            return;
        };
        if shooter
            .last_fire
            .is_some_and(|last| now.saturating_duration_since(last) < FIRE_COOLDOWN)
        {
            return;
        }
        let origin = (shooter.position.x, EYE_HEIGHT, shooter.position.z);
        let horizontal = shooter.pitch.cos();
        let direction = (
            -shooter.angle.sin() * horizontal,
            shooter.pitch.sin(),
            shooter.angle.cos() * horizontal,
        );
        let wall_distance = wall_distance(
            &self.maze,
            shooter.position,
            (direction.0, direction.2),
            FIRE_RANGE,
        );
        let target = self
            .players
            .iter()
            .filter(|(&id, player)| id != shooter_id && player.alive)
            .filter_map(|(&id, player)| {
                ray_hitbox_distance(origin, direction, player.position)
                    .filter(|distance| *distance <= FIRE_RANGE && *distance < wall_distance)
                    .map(|distance| (id, distance))
            })
            .min_by(|left, right| left.1.total_cmp(&right.1))
            .map(|(id, _)| id);

        if let Some(shooter) = self.players.get_mut(&shooter_id) {
            shooter.last_fire = Some(now);
        }
        if let Some(target_id) = target {
            if let Some(target) = self.players.get_mut(&target_id) {
                target.alive = false;
                target.deaths = target.deaths.saturating_add(1);
                target.died_at = Some(now);
                target.input.forward = 0;
                target.input.strafe = 0;
                target.input.fire = false;
            }
            if let Some(shooter) = self.players.get_mut(&shooter_id) {
                shooter.score = shooter.score.saturating_add(1);
            }
        }
    }
}

pub fn run(bind: SocketAddr, level: u8) -> io::Result<()> {
    let socket = UdpSocket::bind(bind)?;
    socket.set_nonblocking(true)?;
    let mut server = Server::new(level)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "level must be 1, 2, or 3"))?;
    let mut next_tick = Instant::now() + TICK_DURATION;
    let mut buffer = [0_u8; MAX_PACKET_SIZE + 1];
    println!("Maze server listening on {bind} (level {level}, capacity {MAX_PLAYERS})");
    if bind.ip().is_loopback() {
        println!("This bind address accepts local clients only");
    } else if let Some(address) = lan_address(bind) {
        println!("Players on the same Wi-Fi can connect to {address}");
    } else if bind.ip().is_unspecified() {
        println!(
            "Use this computer's LAN IP with port {} for Wi-Fi clients",
            bind.port()
        );
    }

    loop {
        receive_packets(&socket, &mut server, &mut buffer);
        let now = Instant::now();
        let mut catch_up_ticks = 0;
        while now >= next_tick && catch_up_ticks < MAX_CATCH_UP_TICKS {
            server.advance_tick(next_tick);
            next_tick += TICK_DURATION;
            catch_up_ticks += 1;
            if server.tick.is_multiple_of(SNAPSHOT_INTERVAL_TICKS) {
                send_snapshots(&socket, &server);
            }
        }
        if now >= next_tick {
            next_tick = now + TICK_DURATION;
        }
        thread::sleep(next_tick.saturating_duration_since(Instant::now()));
    }
}

fn lan_address(bind: SocketAddr) -> Option<SocketAddr> {
    if !bind.ip().is_unspecified() {
        return Some(bind);
    }
    let (local, remote) = if bind.is_ipv4() {
        ("0.0.0.0:0", "8.8.8.8:80")
    } else {
        ("[::]:0", "[2001:4860:4860::8888]:80")
    };
    let probe = UdpSocket::bind(local).ok()?;
    probe.connect(remote).ok()?;
    let ip = probe.local_addr().ok()?.ip();
    Some(SocketAddr::new(ip, bind.port()))
}

fn receive_packets(socket: &UdpSocket, server: &mut Server, buffer: &mut [u8]) {
    for _ in 0..MAX_PACKETS_PER_LOOP {
        match socket.recv_from(buffer) {
            Ok((length, address)) => {
                if length > MAX_PACKET_SIZE {
                    continue;
                }
                let Some(packet) = decode_client(&buffer[..length]) else {
                    continue;
                };
                if let Some(response) = server.handle_packet(address, packet, Instant::now()) {
                    send_packet(socket, address, &response);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
            Err(error) => {
                eprintln!("failed to receive UDP packet: {error}");
                break;
            }
        }
    }
}

fn send_snapshots(socket: &UdpSocket, server: &Server) {
    for player in server.players.values() {
        if let Some(snapshot) = server.snapshot_for(player.id) {
            send_packet(socket, player.address, &snapshot);
        }
    }
}

fn send_packet(socket: &UdpSocket, address: SocketAddr, packet: &ServerPacket) {
    match encode_server(packet) {
        Ok(bytes) if bytes.len() <= MAX_PACKET_SIZE => {
            if let Err(error) = socket.send_to(&bytes, address) {
                eprintln!("failed to send UDP packet to {address}: {error}");
            }
        }
        Ok(bytes) => eprintln!(
            "refusing to send {} byte packet to {address}; maximum is {MAX_PACKET_SIZE}",
            bytes.len()
        ),
        Err(error) => eprintln!("failed to encode packet for {address}: {error}"),
    }
}

fn accepted(player: &Player, level: u8, server_tick: u32) -> ServerPacket {
    ServerPacket::JoinAccepted {
        session: player.session,
        player_id: player.id,
        level,
        server_tick,
    }
}

fn rejected(reason: RejectReason) -> ServerPacket {
    ServerPacket::JoinRejected { reason }
}

fn player_state(player: &Player) -> PlayerState {
    PlayerState {
        id: player.id,
        username: player.username.clone(),
        position: player.position,
        angle: player.angle,
        pitch: player.pitch,
        score: player.score,
        deaths: player.deaths,
        alive: player.alive,
    }
}

fn sequence_is_newer(candidate: u32, previous: u32) -> bool {
    candidate != previous && candidate.wrapping_sub(previous) < (1_u32 << 31)
}

fn mix64(mut value: u64) -> u64 {
    value ^= value >> 30;
    value = value.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value ^= value >> 27;
    value = value.wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

fn ray_hitbox_distance(
    origin: (f32, f32, f32),
    direction: (f32, f32, f32),
    center: Position,
) -> Option<f32> {
    let minimum = (
        center.x - HITBOX_HALF_WIDTH,
        0.0,
        center.z - HITBOX_HALF_WIDTH,
    );
    let maximum = (
        center.x + HITBOX_HALF_WIDTH,
        HITBOX_HEIGHT,
        center.z + HITBOX_HALF_WIDTH,
    );
    let origins = [origin.0, origin.1, origin.2];
    let directions = [direction.0, direction.1, direction.2];
    let minima = [minimum.0, minimum.1, minimum.2];
    let maxima = [maximum.0, maximum.1, maximum.2];
    let mut near = 0.0_f32;
    let mut far = f32::INFINITY;

    for axis in 0..3 {
        if directions[axis].abs() < f32::EPSILON {
            if origins[axis] < minima[axis] || origins[axis] > maxima[axis] {
                return None;
            }
            continue;
        }
        let inverse = directions[axis].recip();
        let first = (minima[axis] - origins[axis]) * inverse;
        let second = (maxima[axis] - origins[axis]) * inverse;
        near = near.max(first.min(second));
        far = far.min(first.max(second));
        if near > far {
            return None;
        }
    }
    Some(near)
}

fn wall_distance(maze: &Maze, origin: Position, direction: (f32, f32), range: f32) -> f32 {
    let mut cell_x = origin.x.floor() as i32;
    let mut cell_z = origin.z.floor() as i32;
    let step_x = if direction.0 < 0.0 { -1 } else { 1 };
    let step_z = if direction.1 < 0.0 { -1 } else { 1 };
    let delta_x = if direction.0.abs() < f32::EPSILON {
        f32::INFINITY
    } else {
        direction.0.abs().recip()
    };
    let delta_z = if direction.1.abs() < f32::EPSILON {
        f32::INFINITY
    } else {
        direction.1.abs().recip()
    };
    let mut side_x = if direction.0 < 0.0 {
        (origin.x - cell_x as f32) * delta_x
    } else {
        (cell_x as f32 + 1.0 - origin.x) * delta_x
    };
    let mut side_z = if direction.1 < 0.0 {
        (origin.z - cell_z as f32) * delta_z
    } else {
        (cell_z as f32 + 1.0 - origin.z) * delta_z
    };

    loop {
        let distance = if side_x < side_z {
            cell_x += step_x;
            let distance = side_x;
            side_x += delta_x;
            distance
        } else {
            cell_z += step_z;
            let distance = side_z;
            side_z += delta_z;
            distance
        };
        if distance > range {
            return range;
        }
        if maze.is_wall(cell_x, cell_z) {
            return distance;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    fn join(server: &mut Server, port: u16, name: &str, now: Instant) -> (u32, u64) {
        match server.handle_packet(
            address(port),
            ClientPacket::Join {
                version: PROTOCOL_VERSION,
                username: name.to_owned(),
            },
            now,
        ) {
            Some(ServerPacket::JoinAccepted {
                player_id, session, ..
            }) => (player_id, session),
            response => panic!("unexpected join response: {response:?}"),
        }
    }

    #[test]
    fn joins_validate_and_repeated_join_is_idempotent() {
        let now = Instant::now();
        let mut server = Server::new(1).unwrap();
        assert_eq!(
            server.handle_packet(
                address(1000),
                ClientPacket::Join {
                    version: PROTOCOL_VERSION + 1,
                    username: "alice".into(),
                },
                now,
            ),
            Some(rejected(RejectReason::VersionMismatch))
        );
        assert_eq!(
            server.handle_packet(
                address(1000),
                ClientPacket::Join {
                    version: PROTOCOL_VERSION,
                    username: "not valid".into(),
                },
                now,
            ),
            Some(rejected(RejectReason::InvalidUsername))
        );
        let first = join(&mut server, 1000, "alice", now);
        let repeated = join(&mut server, 1000, "alice", now);
        assert_eq!(first, repeated);
        assert_eq!(server.player_count(), 1);
        assert_eq!(
            server.handle_packet(
                address(1001),
                ClientPacket::Join {
                    version: PROTOCOL_VERSION,
                    username: "alice".into(),
                },
                now,
            ),
            Some(rejected(RejectReason::NameInUse))
        );
    }

    #[test]
    fn only_new_valid_authenticated_input_moves_and_is_acknowledged() {
        let now = Instant::now();
        let mut server = Server::new(1).unwrap();
        let (id, session) = join(&mut server, 1000, "alice", now);
        let start = server.player(id).unwrap().position;
        server.handle_packet(
            address(1001),
            ClientPacket::Input {
                session,
                sequence: 1,
                forward: 1,
                strafe: 0,
                angle: 0.0,
                pitch: 0.0,
                fire: false,
            },
            now,
        );
        server.handle_packet(
            address(1000),
            ClientPacket::Input {
                session,
                sequence: 2,
                forward: 1,
                strafe: 0,
                angle: 0.4,
                pitch: 0.0,
                fire: false,
            },
            now,
        );
        server.handle_packet(
            address(1000),
            ClientPacket::Input {
                session,
                sequence: 1,
                forward: -1,
                strafe: 0,
                angle: -1.0,
                pitch: 0.0,
                fire: false,
            },
            now,
        );
        server.advance_tick(now);
        let player = server.player(id).unwrap();
        assert!(player.position.distance_squared(start) > 0.0);
        assert!((player.angle - 0.4).abs() < f32::EPSILON);
        assert_eq!(player.acknowledged_input(), 2);
    }

    #[test]
    fn combat_scores_kills_respects_cooldown_and_respawns() {
        let now = Instant::now();
        let mut server = Server::new(1).unwrap();
        let (shooter_id, shooter_session) = join(&mut server, 1000, "alice", now);
        let (target_id, _) = join(&mut server, 1001, "bob", now);

        let (origin, target) = adjacent_open_cells(&server.maze);
        let shot_angle = (origin.x - target.x).atan2(target.z - origin.z);
        {
            let shooter = server.player_mut(shooter_id).unwrap();
            shooter.position = origin;
            shooter.angle = shot_angle;
        }
        server.player_mut(target_id).unwrap().position = target;
        server.handle_packet(
            address(1000),
            ClientPacket::Input {
                session: shooter_session,
                sequence: 1,
                forward: 0,
                strafe: 0,
                angle: shot_angle,
                pitch: 0.0,
                fire: true,
            },
            now,
        );
        server.advance_tick(now);
        assert_eq!(server.player(shooter_id).unwrap().score, 1);
        assert_eq!(server.player(target_id).unwrap().deaths, 1);
        assert!(!server.player(target_id).unwrap().alive);

        {
            let target_player = server.player_mut(target_id).unwrap();
            target_player.alive = true;
            target_player.position = target;
            target_player.died_at = None;
        }
        server.handle_packet(
            address(1000),
            ClientPacket::Input {
                session: shooter_session,
                sequence: 2,
                forward: 0,
                strafe: 0,
                angle: shot_angle,
                pitch: 0.0,
                fire: true,
            },
            now + Duration::from_millis(100),
        );
        server.advance_tick(now + Duration::from_millis(100));
        assert!(server.player(target_id).unwrap().alive);
        assert_eq!(server.player(shooter_id).unwrap().score, 1);

        let second_shot = now + FIRE_COOLDOWN;
        server.handle_packet(
            address(1000),
            ClientPacket::Input {
                session: shooter_session,
                sequence: 3,
                forward: 0,
                strafe: 0,
                angle: shot_angle,
                pitch: 0.0,
                fire: true,
            },
            second_shot,
        );
        server.advance_tick(second_shot);
        assert!(!server.player(target_id).unwrap().alive);
        assert_eq!(server.player(shooter_id).unwrap().score, 2);

        server.advance_tick(second_shot + RESPAWN_DELAY);
        assert!(server.player(target_id).unwrap().alive);
    }

    #[test]
    fn full_server_rejects_join_and_snapshots_fit_packet_limit() {
        let now = Instant::now();
        let mut server = Server::new(1).unwrap();
        for index in 0..MAX_PLAYERS {
            let username = format!("player{index:010}");
            join(&mut server, 1000 + index as u16, &username, now);
        }
        assert_eq!(server.player_count(), MAX_PLAYERS);
        assert_eq!(
            server.handle_packet(
                address(2000),
                ClientPacket::Join {
                    version: PROTOCOL_VERSION,
                    username: "extra".into(),
                },
                now,
            ),
            Some(rejected(RejectReason::ServerFull))
        );

        for player in server.players.values_mut() {
            player.score = u16::MAX;
            player.deaths = u16::MAX;
        }
        let snapshot = server.snapshot_for(1).unwrap();
        let encoded = encode_server(&snapshot).unwrap();
        assert!(encoded.len() <= MAX_PACKET_SIZE, "{} bytes", encoded.len());
    }

    #[test]
    fn wall_blocks_hitscan() {
        let now = Instant::now();
        let mut server = Server::new(1).unwrap();
        let (shooter_id, shooter_session) = join(&mut server, 1000, "alice", now);
        let (target_id, _) = join(&mut server, 1001, "bob", now);
        let (origin, target) = open_cells_separated_by_wall(&server.maze);
        let shot_angle = (origin.x - target.x).atan2(target.z - origin.z);
        {
            let shooter = server.player_mut(shooter_id).unwrap();
            shooter.position = origin;
            shooter.angle = shot_angle;
        }
        server.player_mut(target_id).unwrap().position = target;
        server.handle_packet(
            address(1000),
            ClientPacket::Input {
                session: shooter_session,
                sequence: 1,
                forward: 0,
                strafe: 0,
                angle: shot_angle,
                pitch: 0.0,
                fire: true,
            },
            now,
        );
        server.advance_tick(now);
        assert!(server.player(target_id).unwrap().alive);
        assert_eq!(server.player(shooter_id).unwrap().score, 0);
    }

    #[test]
    fn three_dimensional_hitbox_accepts_body_shots_and_rejects_high_shots() {
        let target = Position { x: 0.0, z: 3.0 };
        assert!(ray_hitbox_distance((0.0, EYE_HEIGHT, 0.0), (0.0, 0.0, 1.0), target).is_some());

        let pitch = 0.8_f32;
        assert!(ray_hitbox_distance(
            (0.0, EYE_HEIGHT, 0.0),
            (0.0, pitch.sin(), pitch.cos()),
            target,
        )
        .is_none());
    }

    fn adjacent_open_cells(maze: &Maze) -> (Position, Position) {
        for z in 1..i32::from(maze.height()) - 1 {
            for x in 1..i32::from(maze.width()) - 2 {
                if !maze.is_wall(x, z) && !maze.is_wall(x + 1, z) {
                    return (
                        Position {
                            x: x as f32 + 0.5,
                            z: z as f32 + 0.5,
                        },
                        Position {
                            x: x as f32 + 1.5,
                            z: z as f32 + 0.5,
                        },
                    );
                }
            }
        }
        panic!("maze has no adjacent open cells");
    }

    fn open_cells_separated_by_wall(maze: &Maze) -> (Position, Position) {
        for z in 1..i32::from(maze.height()) - 1 {
            for x in 1..i32::from(maze.width()) - 3 {
                if !maze.is_wall(x, z) && maze.is_wall(x + 1, z) && !maze.is_wall(x + 2, z) {
                    return (
                        Position {
                            x: x as f32 + 0.5,
                            z: z as f32 + 0.5,
                        },
                        Position {
                            x: x as f32 + 2.5,
                            z: z as f32 + 0.5,
                        },
                    );
                }
            }
        }
        panic!("maze has no open cells separated by a wall");
    }
}
