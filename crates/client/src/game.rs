use crate::network::{self, Connection};
use crate::render::{Renderer, ViewState};
use macroquad::prelude::*;
use maze_shared::{
    apply_movement, decode_server, normalize_angle, ClientPacket, Maze, PlayerState, Position,
    ServerPacket, Snapshot, MAX_PACKET_SIZE,
};
use std::collections::VecDeque;
use std::io;
use std::time::Instant;

const INPUT_INTERVAL: f32 = 1.0 / 60.0;
const SNAPSHOT_WARNING_SECONDS: f64 = 1.5;
const AUTOMATION_WARMUP_FRAMES: u16 = 30;
const AUTOMATION_DRIVE_SECONDS: f32 = 2.0;
const AUTOMATION_WAIT_SECONDS: f32 = 15.0;

#[derive(Clone, Copy, Default)]
struct Controls {
    forward: i8,
    strafe: i8,
    turn: f32,
    fire: bool,
}

impl Controls {
    fn live() -> Self {
        Self {
            forward: i8::from(is_key_down(KeyCode::W)) - i8::from(is_key_down(KeyCode::S)),
            strafe: i8::from(is_key_down(KeyCode::D)) - i8::from(is_key_down(KeyCode::A)),
            turn: f32::from(is_key_down(KeyCode::E)) - f32::from(is_key_down(KeyCode::Q)),
            fire: is_key_down(KeyCode::Space) || is_mouse_button_down(MouseButton::Left),
        }
    }

    fn automated(active: bool) -> Self {
        Self {
            forward: i8::from(active),
            turn: f32::from(active) * 0.35,
            ..Self::default()
        }
    }
}

struct Automation {
    before_path: String,
    after_path: String,
    expected_players: usize,
    minimum_fps: f32,
    frame: u16,
    waiting_seconds: f32,
    driving_seconds: f32,
    skip_capture_frame: bool,
    start_pose: Option<(Position, f32)>,
}

impl Automation {
    fn from_environment() -> Result<Option<Self>, String> {
        let Ok(before_path) = std::env::var("MAZE_SCREENSHOT_BEFORE") else {
            return Ok(None);
        };
        let after_path = std::env::var("MAZE_SCREENSHOT")
            .map_err(|_| "MAZE_SCREENSHOT is required with MAZE_SCREENSHOT_BEFORE".to_owned())?;
        let expected_players = environment_value("MAZE_EXPECT_PLAYERS", 1_usize)?;
        let minimum_fps = environment_value("MAZE_MIN_FPS", 50.0_f32)?;
        if !(1..=maze_shared::MAX_PLAYERS).contains(&expected_players) {
            return Err(format!(
                "MAZE_EXPECT_PLAYERS must be between 1 and {}",
                maze_shared::MAX_PLAYERS
            ));
        }
        if !minimum_fps.is_finite() || minimum_fps < 0.0 {
            return Err("MAZE_MIN_FPS must be a non-negative number".to_owned());
        }
        Ok(Some(Self {
            before_path,
            after_path,
            expected_players,
            minimum_fps,
            frame: 0,
            waiting_seconds: 0.0,
            driving_seconds: 0.0,
            skip_capture_frame: false,
            start_pose: None,
        }))
    }

    fn ready(&self, client: &ClientState) -> bool {
        client.local.is_some() && client.player_count >= self.expected_players
    }
}

fn environment_value<T>(name: &str, default: T) -> Result<T, String>
where
    T: std::str::FromStr,
{
    match std::env::var(name) {
        Ok(value) => value
            .parse()
            .map_err(|_| format!("{name} has an invalid value: {value}")),
        Err(_) => Ok(default),
    }
}

#[derive(Clone, Copy)]
struct PendingInput {
    sequence: u32,
    forward: i8,
    strafe: i8,
    angle: f32,
    pitch: f32,
}

#[derive(Clone)]
pub(crate) struct RemotePlayer {
    pub(crate) state: PlayerState,
    pub(crate) display_position: Position,
    pub(crate) display_angle: f32,
}

pub async fn run(connection: Connection, maze: Maze, level_name: String) {
    macroquad::window::gl_set_drawcall_buffer_capacity(48_000, 64_000);
    let mut client = ClientState::new(connection, maze);
    let renderer = Renderer::new(&client.maze);
    let mut fps_samples = VecDeque::with_capacity(90);
    let capture_path = std::env::var("MAZE_SCREENSHOT").ok();
    let mut automation = Automation::from_environment().unwrap_or_else(|error| {
        eprintln!("Automation configuration error: {error}");
        std::process::exit(2);
    });
    let mut rendered_frames = 0_u16;
    let mut fullscreen = false;
    set_cursor_grab(true);
    show_mouse(false);

    loop {
        let raw_frame_time = get_frame_time();
        let frame_time = raw_frame_time.min(0.1);
        if is_key_pressed(KeyCode::Escape) || is_quit_requested() {
            client.leave();
            break;
        }
        if is_key_pressed(KeyCode::F11) {
            fullscreen = !fullscreen;
            set_fullscreen(fullscreen);
            client.reset_mouse_baseline();
        }

        client.receive();
        let controls = if let Some(automation) = &automation {
            Controls::automated(automation.start_pose.is_some())
        } else {
            Controls::live()
        };
        client.update(frame_time, controls, automation.is_some());
        update_fps(&mut fps_samples, raw_frame_time);

        let local = client.local.as_ref();
        let view = ViewState {
            maze: &client.maze,
            local,
            remotes: &client.remotes,
            level_name: &level_name,
            player_count: client.player_count,
            average_fps: average_fps(&fps_samples),
            connection_warning: client.last_snapshot.elapsed().as_secs_f64()
                > SNAPSHOT_WARNING_SECONDS,
            show_scoreboard: is_key_down(KeyCode::Tab),
            weapon_recoil: client.weapon_recoil,
            muzzle_flash: client.muzzle_flash > 0.0,
            hit_marker: client.hit_marker > 0.0,
            show_hitboxes: is_key_down(KeyCode::H),
        };
        renderer.draw(&view);
        rendered_frames = rendered_frames.saturating_add(1);
        if let Some(automation) = &mut automation {
            if automation.ready(&client) {
                automation.frame = automation.frame.saturating_add(1);
                if automation.frame == AUTOMATION_WARMUP_FRAMES {
                    get_screen_data().export_png(&automation.before_path);
                    automation.start_pose = client
                        .local
                        .as_ref()
                        .map(|local| (local.position, local.angle));
                    automation.skip_capture_frame = true;
                    fps_samples.clear();
                } else if automation.start_pose.is_some() {
                    if automation.skip_capture_frame {
                        automation.skip_capture_frame = false;
                        fps_samples.clear();
                    } else {
                        automation.driving_seconds += frame_time;
                    }
                }
                if automation.driving_seconds >= AUTOMATION_DRIVE_SECONDS {
                    get_screen_data().export_png(&automation.after_path);
                    let result = verify_automation(automation, &client, average_fps(&fps_samples));
                    client.leave();
                    match result {
                        Ok(summary) => println!("Automated client check passed: {summary}"),
                        Err(error) => {
                            eprintln!("Automated client check failed: {error}");
                            std::process::exit(1);
                        }
                    }
                    break;
                }
            } else {
                automation.waiting_seconds += frame_time;
                if automation.waiting_seconds >= AUTOMATION_WAIT_SECONDS {
                    eprintln!(
                        "Automated client check failed: expected {} players, observed {}",
                        automation.expected_players, client.player_count
                    );
                    client.leave();
                    std::process::exit(1);
                }
            }
        } else if rendered_frames == 90 {
            if let Some(path) = &capture_path {
                get_screen_data().export_png(path);
                client.leave();
                break;
            }
        }
        next_frame().await;
    }
    set_cursor_grab(false);
    show_mouse(true);
}

struct ClientState {
    connection: Connection,
    maze: Maze,
    local: Option<PlayerState>,
    remotes: Vec<RemotePlayer>,
    pending: VecDeque<PendingInput>,
    next_sequence: u32,
    input_accumulator: f32,
    ping_accumulator: f32,
    started: Instant,
    last_snapshot: Instant,
    player_count: usize,
    weapon_recoil: f32,
    muzzle_flash: f32,
    visual_fire_cooldown: f32,
    last_mouse_position: Option<Vec2>,
    look_angle: Option<f32>,
    look_pitch: Option<f32>,
    latest_server_tick: Option<u32>,
    hit_marker: f32,
}

impl ClientState {
    fn new(connection: Connection, maze: Maze) -> Self {
        Self {
            connection,
            maze,
            local: None,
            remotes: Vec::new(),
            pending: VecDeque::new(),
            next_sequence: 1,
            input_accumulator: 0.0,
            ping_accumulator: 0.0,
            started: Instant::now(),
            last_snapshot: Instant::now(),
            player_count: 1,
            weapon_recoil: 0.0,
            muzzle_flash: 0.0,
            visual_fire_cooldown: 0.0,
            last_mouse_position: None,
            look_angle: None,
            look_pitch: None,
            latest_server_tick: None,
            hit_marker: 0.0,
        }
    }

    fn receive(&mut self) {
        let mut buffer = [0_u8; MAX_PACKET_SIZE];
        loop {
            match self.connection.socket.recv_from(&mut buffer) {
                Ok((length, source)) if source == self.connection.server => {
                    match decode_server(&buffer[..length]) {
                        Some(ServerPacket::Snapshot(snapshot)) => self.apply_snapshot(snapshot),
                        Some(ServerPacket::Pong { .. }) => {}
                        _ => {}
                    }
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
    }

    fn apply_snapshot(&mut self, snapshot: Snapshot) {
        if self.latest_server_tick.is_some_and(|latest| {
            snapshot.server_tick == latest || !sequence_after(snapshot.server_tick, latest)
        }) {
            return;
        }
        self.latest_server_tick = Some(snapshot.server_tick);
        let Some(authoritative) = snapshot
            .players
            .iter()
            .find(|player| player.id == self.connection.player_id)
            .cloned()
        else {
            return;
        };

        self.last_snapshot = Instant::now();
        self.player_count = snapshot.players.len();
        self.pending
            .retain(|input| sequence_after(input.sequence, snapshot.acknowledged_input));

        let respawned = self
            .local
            .as_ref()
            .is_some_and(|local| !local.alive && authoritative.alive);
        if self.look_angle.is_none() || respawned {
            self.look_angle = Some(authoritative.angle);
            self.look_pitch = Some(authoritative.pitch);
        }
        if self
            .local
            .as_ref()
            .is_some_and(|local| authoritative.score > local.score)
        {
            self.hit_marker = 0.25;
        }

        let mut predicted = authoritative;
        for input in &self.pending {
            predicted.angle = input.angle;
            predicted.pitch = input.pitch;
            apply_movement(
                &self.maze,
                &mut predicted.position,
                &mut predicted.angle,
                input.forward,
                input.strafe,
                0.0,
                INPUT_INTERVAL,
            );
        }
        if let Some(look_angle) = self.look_angle {
            predicted.angle = look_angle;
        }
        if let Some(look_pitch) = self.look_pitch {
            predicted.pitch = look_pitch;
        }
        self.local = Some(predicted);

        self.remotes.retain(|remote| {
            snapshot
                .players
                .iter()
                .any(|player| player.id == remote.state.id)
        });
        for player in snapshot
            .players
            .into_iter()
            .filter(|player| player.id != self.connection.player_id)
        {
            if let Some(remote) = self
                .remotes
                .iter_mut()
                .find(|remote| remote.state.id == player.id)
            {
                remote.state = player;
            } else {
                self.remotes.push(RemotePlayer {
                    display_position: player.position,
                    display_angle: player.angle,
                    state: player,
                });
            }
        }
    }

    fn update(&mut self, delta: f32, controls: Controls, automated: bool) {
        if !automated {
            let current_mouse = Vec2::from(mouse_position());
            if let Some(previous_mouse) = self.last_mouse_position {
                if let Some(look_angle) = &mut self.look_angle {
                    *look_angle =
                        normalize_angle(*look_angle + (current_mouse.x - previous_mouse.x) * 0.003);
                }
                if let Some(look_pitch) = &mut self.look_pitch {
                    *look_pitch = (*look_pitch - (current_mouse.y - previous_mouse.y) * 0.003)
                        .clamp(-1.25, 1.25);
                }
            }
            self.last_mouse_position = Some(current_mouse);
        }
        if let Some(look_angle) = &mut self.look_angle {
            *look_angle = normalize_angle(*look_angle + controls.turn * 2.4 * delta);
            if let Some(local) = &mut self.local {
                local.angle = *look_angle;
            }
        }
        if let (Some(look_pitch), Some(local)) = (self.look_pitch, &mut self.local) {
            local.pitch = look_pitch;
        }
        self.weapon_recoil = (self.weapon_recoil - delta * 5.5).max(0.0);
        self.muzzle_flash = (self.muzzle_flash - delta).max(0.0);
        self.hit_marker = (self.hit_marker - delta).max(0.0);
        self.visual_fire_cooldown = (self.visual_fire_cooldown - delta).max(0.0);
        if controls.fire && self.visual_fire_cooldown == 0.0 {
            self.weapon_recoil = 1.0;
            self.muzzle_flash = 0.065;
            self.visual_fire_cooldown = 0.3;
        }

        for remote in &mut self.remotes {
            let blend = (delta * 12.0).min(1.0);
            remote.display_position.x +=
                (remote.state.position.x - remote.display_position.x) * blend;
            remote.display_position.z +=
                (remote.state.position.z - remote.display_position.z) * blend;
            remote.display_angle = normalize_angle(
                remote.display_angle
                    + normalize_angle(remote.state.angle - remote.display_angle) * blend,
            );
        }

        self.input_accumulator = (self.input_accumulator + delta).min(INPUT_INTERVAL * 4.0);
        while self.input_accumulator >= INPUT_INTERVAL {
            self.input_accumulator -= INPUT_INTERVAL;
            self.send_input(controls);
        }

        self.ping_accumulator += delta;
        if self.ping_accumulator >= 1.0 {
            self.ping_accumulator -= 1.0;
            let millis = self.started.elapsed().as_millis() as u32;
            network::send(
                &self.connection.socket,
                self.connection.server,
                &ClientPacket::Ping {
                    session: self.connection.session,
                    client_time: millis,
                },
            );
        }
    }

    fn send_input(&mut self, controls: Controls) {
        let forward = controls.forward;
        let strafe = controls.strafe;
        let angle = self.look_angle.unwrap_or(0.0);
        let pitch = self.look_pitch.unwrap_or(0.0);
        let fire = controls.fire;
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.wrapping_add(1);

        let packet = ClientPacket::Input {
            session: self.connection.session,
            sequence,
            forward,
            strafe,
            angle,
            pitch,
            fire,
        };
        if network::send(&self.connection.socket, self.connection.server, &packet) {
            self.pending.push_back(PendingInput {
                sequence,
                forward,
                strafe,
                angle,
                pitch,
            });
            if let Some(local) = &mut self.local {
                local.angle = angle;
                local.pitch = pitch;
                apply_movement(
                    &self.maze,
                    &mut local.position,
                    &mut local.angle,
                    forward,
                    strafe,
                    0.0,
                    INPUT_INTERVAL,
                );
            }
        }
    }

    fn leave(&self) {
        network::send(
            &self.connection.socket,
            self.connection.server,
            &ClientPacket::Leave {
                session: self.connection.session,
            },
        );
    }

    fn reset_mouse_baseline(&mut self) {
        self.last_mouse_position = None;
    }
}

fn verify_automation(
    automation: &Automation,
    client: &ClientState,
    average_fps: f32,
) -> Result<String, String> {
    let (start_position, start_angle) = automation
        .start_pose
        .ok_or_else(|| "the baseline pose was not captured".to_owned())?;
    let local = client
        .local
        .as_ref()
        .ok_or_else(|| "the local player disappeared".to_owned())?;
    let distance = local.position.distance_squared(start_position).sqrt();
    let turn = normalize_angle(local.angle - start_angle).abs();
    validate_automation(
        distance,
        turn,
        average_fps,
        automation.minimum_fps,
        client.player_count,
        automation.expected_players,
    )
}

fn validate_automation(
    distance: f32,
    turn: f32,
    average_fps: f32,
    minimum_fps: f32,
    player_count: usize,
    expected_players: usize,
) -> Result<String, String> {
    if distance < 0.25 {
        return Err(format!("player moved only {distance:.2} world units"));
    }
    if turn < 0.25 {
        return Err(format!("camera turned only {turn:.2} radians"));
    }
    if player_count < expected_players {
        return Err(format!(
            "expected {} players, observed {}",
            expected_players, player_count
        ));
    }
    if average_fps < minimum_fps {
        return Err(format!(
            "average FPS {average_fps:.1} was below {:.1}",
            minimum_fps
        ));
    }
    Ok(format!(
        "moved {distance:.2} units, turned {turn:.2} rad, {average_fps:.1} FPS, {}/{} players",
        player_count, expected_players
    ))
}

fn sequence_after(sequence: u32, acknowledged: u32) -> bool {
    sequence != acknowledged && sequence.wrapping_sub(acknowledged) < (1_u32 << 31)
}

fn update_fps(samples: &mut VecDeque<f32>, frame_time: f32) {
    if samples.len() == samples.capacity() {
        samples.pop_front();
    }
    samples.push_back(frame_time);
}

fn average_fps(samples: &VecDeque<f32>) -> f32 {
    let total: f32 = samples.iter().sum();
    if total > 0.0 {
        samples.len() as f32 / total
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::{sequence_after, validate_automation};

    #[test]
    fn sequence_order_handles_duplicates_stale_values_and_wraparound() {
        assert!(sequence_after(11, 10));
        assert!(!sequence_after(10, 10));
        assert!(!sequence_after(9, 10));
        assert!(sequence_after(0, u32::MAX));
    }

    #[test]
    fn automated_check_enforces_every_threshold() {
        assert!(validate_automation(1.0, 0.5, 60.0, 50.0, 2, 2).is_ok());
        assert!(validate_automation(0.1, 0.5, 60.0, 50.0, 2, 2).is_err());
        assert!(validate_automation(1.0, 0.1, 60.0, 50.0, 2, 2).is_err());
        assert!(validate_automation(1.0, 0.5, 40.0, 50.0, 2, 2).is_err());
        assert!(validate_automation(1.0, 0.5, 60.0, 50.0, 1, 2).is_err());
    }
}
