use crate::game::RemotePlayer;
use macroquad::prelude::*;
use maze_shared::{Maze, PlayerState, Position, MAX_PLAYERS};

const SKY: Color = Color::new(0.28, 0.43, 0.55, 1.0);
const SAND: Color = Color::new(0.57, 0.50, 0.38, 1.0);
const SAND_LIGHT: Color = Color::new(0.68, 0.61, 0.47, 1.0);
const SAND_DARK: Color = Color::new(0.34, 0.30, 0.24, 1.0);
const FLOOR: Color = Color::new(0.10, 0.12, 0.12, 1.0);
const ACCENT: Color = Color::new(0.92, 0.68, 0.18, 1.0);
const WALL_HEIGHT: f32 = 2.35;
const BOUNDARY_HEIGHT: f32 = 3.4;

pub struct ViewState<'a> {
    pub maze: &'a Maze,
    pub local: Option<&'a PlayerState>,
    pub remotes: &'a [RemotePlayer],
    pub level_name: &'a str,
    pub player_count: usize,
    pub average_fps: f32,
    pub connection_warning: bool,
    pub show_scoreboard: bool,
    pub weapon_recoil: f32,
    pub muzzle_flash: bool,
    pub hit_marker: bool,
    pub show_hitboxes: bool,
}

pub struct Renderer {
    environment: Mesh,
    wall_centers: Vec<Vec3>,
    viewmodel: Mesh,
    muzzle_flash: Mesh,
}

impl Renderer {
    pub fn new(maze: &Maze) -> Self {
        let mut geometry = MeshBuilder::default();
        let mut wall_centers = Vec::new();
        for z in 0..maze.height() {
            for x in 0..maze.width() {
                if maze.is_wall(i32::from(x), i32::from(z)) {
                    let boundary =
                        x == 0 || z == 0 || x == maze.width() - 1 || z == maze.height() - 1;
                    let height = if boundary {
                        BOUNDARY_HEIGHT
                    } else {
                        WALL_HEIGHT
                    };
                    let variation = (usize::from(x) * 31 + usize::from(z) * 17) % 5;
                    let center = vec3(f32::from(x) + 0.5, height / 2.0, f32::from(z) + 0.5);
                    let color = if boundary {
                        shade(SAND_DARK, 0.72)
                    } else if variation == 0 {
                        SAND_LIGHT
                    } else {
                        SAND
                    };
                    geometry.add_wall(center, vec3(1.0, height, 1.0), color);
                    geometry.add_wall(
                        center + vec3(0.0, -height / 2.0 + 0.1, 0.0),
                        vec3(1.04, 0.18, 1.04),
                        SAND_DARK,
                    );
                    wall_centers.push(center);
                }
            }
        }
        let (viewmodel, muzzle_flash) = build_viewmodel();
        Self {
            environment: geometry.finish(),
            wall_centers,
            viewmodel,
            muzzle_flash,
        }
    }

    pub fn draw(&self, view: &ViewState<'_>) {
        clear_background(SKY);
        if let Some(local) = view.local {
            self.draw_world(local, view);
        }
        if view.local.is_some_and(|player| player.alive) {
            self.draw_viewmodel(view.weapon_recoil, view.muzzle_flash);
        }
        set_default_camera();
        self.draw_hud(view);
    }

    fn draw_viewmodel(&self, recoil: f32, muzzle_flash: bool) {
        set_camera(&Camera3D {
            position: vec3(0.0, 0.04 - recoil * 0.025, -1.15 - recoil * 0.045),
            target: vec3(0.0, 0.05 + recoil * 0.02, 1.0),
            up: vec3(0.0, 1.0, 0.0),
            fovy: 55.0_f32.to_radians(),
            z_near: 0.01,
            z_far: 5.0,
            ..Default::default()
        });
        clear_depth_buffer();
        draw_mesh(&self.viewmodel);
        if muzzle_flash {
            draw_mesh(&self.muzzle_flash);
        }
    }

    fn draw_world(&self, local: &PlayerState, view: &ViewState<'_>) {
        let recoil = view.weapon_recoil * 0.018;
        let eye = vec3(local.position.x, 1.62, local.position.z);
        let horizontal = local.pitch.cos();
        let direction = vec3(
            -local.angle.sin() * horizontal,
            local.pitch.sin() + recoil,
            local.angle.cos() * horizontal,
        )
        .normalize();
        let camera = Camera3D {
            position: eye,
            target: eye + direction,
            up: vec3(0.0, 1.0, 0.0),
            fovy: 68.0_f32.to_radians(),
            z_near: 0.03,
            z_far: 40.0,
            ..Default::default()
        };
        set_camera(&camera);

        draw_cube(
            vec3(
                f32::from(view.maze.width()) / 2.0,
                -0.06,
                f32::from(view.maze.height()) / 2.0,
            ),
            vec3(
                f32::from(view.maze.width()),
                0.1,
                f32::from(view.maze.height()),
            ),
            None,
            FLOOR,
        );
        draw_grid(
            u32::from(view.maze.width()) * 2,
            1.0,
            Color::new(0.08, 0.095, 0.095, 1.0),
            Color::new(0.16, 0.18, 0.17, 1.0),
        );
        draw_mesh(&self.environment);

        for remote in view.remotes.iter().filter(|remote| remote.state.alive) {
            draw_soldier(remote.display_position, remote.display_angle);
            if view.show_hitboxes {
                draw_cube_wires(
                    vec3(remote.display_position.x, 0.875, remote.display_position.z),
                    vec3(0.6, 1.75, 0.6),
                    RED,
                );
            }
        }
    }

    fn draw_hud(&self, view: &ViewState<'_>) {
        let width = screen_width();
        let height = screen_height();
        let gap = 5.0 + view.weapon_recoil * 7.0;
        draw_line(
            width / 2.0 - gap - 8.0,
            height / 2.0,
            width / 2.0 - gap,
            height / 2.0,
            2.0,
            WHITE,
        );
        if view.hit_marker {
            let center = vec2(width / 2.0, height / 2.0);
            for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                draw_line(
                    center.x + x * 7.0,
                    center.y + y * 7.0,
                    center.x + x * 15.0,
                    center.y + y * 15.0,
                    3.0,
                    RED,
                );
            }
        }
        draw_line(
            width / 2.0 + gap,
            height / 2.0,
            width / 2.0 + gap + 8.0,
            height / 2.0,
            2.0,
            WHITE,
        );
        draw_line(
            width / 2.0,
            height / 2.0 - gap - 8.0,
            width / 2.0,
            height / 2.0 - gap,
            2.0,
            WHITE,
        );
        draw_circle(width / 2.0, height / 2.0, 1.5, WHITE);
        draw_line(
            width / 2.0,
            height / 2.0 + gap,
            width / 2.0,
            height / 2.0 + gap + 8.0,
            2.0,
            WHITE,
        );

        panel(14.0, 14.0, 265.0, 62.0);
        draw_text("MAZE STRIKE", 28.0, 42.0, 27.0, WHITE);
        draw_text(
            format!(
                "{}   {}/{} ONLINE",
                view.level_name, view.player_count, MAX_PLAYERS
            ),
            29.0,
            64.0,
            18.0,
            ACCENT,
        );

        panel(width - 122.0, 14.0, 108.0, 39.0);
        draw_text(
            format!("FPS {:>3.0}", view.average_fps),
            width - 108.0,
            41.0,
            21.0,
            WHITE,
        );

        panel(14.0, height - 76.0, 375.0, 62.0);
        if let Some(local) = view.local {
            draw_text(&local.username, 29.0, height - 48.0, 23.0, WHITE);
            draw_text(
                format!("KILLS {:02}   DEATHS {:02}", local.score, local.deaths),
                29.0,
                height - 25.0,
                19.0,
                ACCENT,
            );
            if !local.alive {
                center_text(
                    "ELIMINATED - RESPAWNING",
                    height / 2.0 + 52.0,
                    25.0,
                    Color::new(0.95, 0.25, 0.18, 1.0),
                );
            }
        } else {
            draw_text("DEPLOYING...", 29.0, height - 39.0, 22.0, WHITE);
        }

        let controls = "WASD MOVE   MOUSE AIM/FIRE   H HITBOX   TAB SCORES   F11 FULLSCREEN";
        let controls_width = measure_text(controls, None, 17, 1.0).width;
        panel(
            width - controls_width - 38.0,
            height - 48.0,
            controls_width + 24.0,
            34.0,
        );
        draw_text(
            controls,
            width - controls_width - 26.0,
            height - 25.0,
            17.0,
            WHITE,
        );

        self.draw_minimap(view);
        if view.show_scoreboard {
            self.draw_scoreboard(view);
        }
        if view.connection_warning {
            center_text(
                "CONNECTION INTERRUPTED",
                38.0,
                23.0,
                Color::new(1.0, 0.22, 0.15, 1.0),
            );
        }
    }

    fn draw_minimap(&self, view: &ViewState<'_>) {
        let available = (screen_height() * 0.30).min(240.0);
        let cell = available / f32::from(view.maze.width().max(view.maze.height()));
        let map_width = f32::from(view.maze.width()) * cell;
        let map_height = f32::from(view.maze.height()) * cell;
        let origin = vec2(screen_width() - map_width - 18.0, 64.0);
        draw_rectangle(
            origin.x - 7.0,
            origin.y - 7.0,
            map_width + 14.0,
            map_height + 14.0,
            Color::new(0.04, 0.055, 0.06, 0.9),
        );
        draw_rectangle_lines(
            origin.x - 7.0,
            origin.y - 7.0,
            map_width + 14.0,
            map_height + 14.0,
            2.0,
            Color::new(0.58, 0.62, 0.60, 1.0),
        );
        for wall in &self.wall_centers {
            draw_rectangle(
                origin.x + (wall.x - 0.5) * cell,
                origin.y + (wall.z - 0.5) * cell,
                cell.max(1.0),
                cell.max(1.0),
                Color::new(0.56, 0.57, 0.53, 1.0),
            );
        }
        for remote in view.remotes.iter().filter(|remote| remote.state.alive) {
            let point = map_point(origin, cell, remote.display_position);
            draw_circle(point.x, point.y, (cell * 0.3).max(2.0), RED);
        }
        if let Some(local) = view.local {
            let point = map_point(origin, cell, local.position);
            let direction = vec2(-local.angle.sin(), local.angle.cos());
            let side = vec2(direction.y, -direction.x);
            let tip = point + direction * (cell * 0.72).max(7.0);
            draw_triangle(
                tip,
                point - direction * 3.0 + side * 4.5,
                point - direction * 3.0 - side * 4.5,
                ACCENT,
            );
        }
    }

    fn draw_scoreboard(&self, view: &ViewState<'_>) {
        let mut players: Vec<_> = view.remotes.iter().map(|remote| &remote.state).collect();
        if let Some(local) = view.local {
            players.push(local);
        }
        players.sort_unstable_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.username.cmp(&right.username))
        });
        let panel_width = 390.0;
        let panel_height = 66.0 + players.len() as f32 * 24.0;
        let x = (screen_width() - panel_width) / 2.0;
        let y = 75.0;
        draw_rectangle(
            x,
            y,
            panel_width,
            panel_height,
            Color::new(0.035, 0.045, 0.05, 0.96),
        );
        draw_rectangle_lines(x, y, panel_width, panel_height, 2.0, ACCENT);
        draw_text("MATCH SCOREBOARD", x + 18.0, y + 29.0, 24.0, WHITE);
        draw_text("OPERATOR", x + 18.0, y + 54.0, 17.0, ACCENT);
        draw_text("KILLS     DEATHS", x + 225.0, y + 54.0, 17.0, ACCENT);
        for (index, player) in players.into_iter().enumerate() {
            let row_y = y + 78.0 + index as f32 * 24.0;
            let color = if Some(player.id) == view.local.map(|local| local.id) {
                ACCENT
            } else {
                WHITE
            };
            draw_text(&player.username, x + 18.0, row_y, 18.0, color);
            draw_text(
                format!("{:>5}     {:>6}", player.score, player.deaths),
                x + 225.0,
                row_y,
                18.0,
                color,
            );
        }
    }
}

fn clear_depth_buffer() {
    // The world camera has already flushed. Clear only depth so the viewmodel
    // keeps its own 3D occlusion without being hidden by nearby world geometry.
    let mut gl = unsafe { get_internal_gl() };
    gl.flush();
    gl.quad_context
        .begin_default_pass(macroquad::miniquad::PassAction::Clear {
            color: None,
            depth: Some(1.0),
            stencil: None,
        });
    gl.quad_context.end_render_pass();
}

fn draw_soldier(position: Position, angle: f32) {
    let center = vec3(position.x, 0.0, position.z);
    let forward = vec3(-angle.sin(), 0.0, angle.cos());
    let right = vec3(-forward.z, 0.0, forward.x);
    let uniform = Color::new(0.18, 0.25, 0.22, 1.0);
    let vest = Color::new(0.10, 0.13, 0.12, 1.0);
    let skin = Color::new(0.58, 0.42, 0.31, 1.0);

    draw_cylinder(
        center + vec3(0.0, 0.01, 0.0),
        0.27,
        0.27,
        0.015,
        None,
        Color::new(0.02, 0.025, 0.025, 0.7),
    );

    let mut model = MeshBuilder::default();
    model.add_box(
        center + right * 0.12 + vec3(0.0, 0.33, 0.0),
        vec3(0.17, 0.66, 0.19),
        angle,
        vest,
    );
    model.add_box(
        center - right * 0.12 + vec3(0.0, 0.33, 0.0),
        vec3(0.17, 0.66, 0.19),
        angle,
        vest,
    );
    model.add_box(
        center + vec3(0.0, 1.0, 0.0),
        vec3(0.48, 0.62, 0.3),
        angle,
        uniform,
    );
    model.add_box(
        center + forward * 0.17 + vec3(0.0, 1.0, 0.0),
        vec3(0.38, 0.48, 0.13),
        angle,
        vest,
    );
    model.add_box(
        center + right * 0.31 + vec3(0.0, 0.96, 0.0),
        vec3(0.13, 0.5, 0.15),
        angle,
        uniform,
    );
    model.add_box(
        center - right * 0.31 + vec3(0.0, 0.96, 0.0),
        vec3(0.13, 0.5, 0.15),
        angle,
        uniform,
    );
    model.add_box(
        center + forward * 0.35 + vec3(0.0, 1.02, 0.0),
        vec3(0.11, 0.11, 0.68),
        angle,
        Color::new(0.09, 0.10, 0.10, 1.0),
    );
    draw_mesh(&model.finish());
    draw_sphere(center + vec3(0.0, 1.5, 0.0), 0.16, None, skin);
    draw_sphere(
        center + vec3(0.0, 1.57, 0.0),
        0.18,
        None,
        Color::new(0.12, 0.17, 0.15, 1.0),
    );
}

fn build_viewmodel() -> (Mesh, Mesh) {
    let metal = Color::new(0.08, 0.09, 0.095, 1.0);
    let metal_light = Color::new(0.20, 0.22, 0.21, 1.0);
    let wood = Color::new(0.42, 0.21, 0.075, 1.0);
    let wood_light = Color::new(0.58, 0.33, 0.12, 1.0);
    let glove = Color::new(0.09, 0.105, 0.10, 1.0);
    let sleeve = Color::new(0.12, 0.20, 0.17, 1.0);
    let mut body = MeshBuilder::default();

    body.add_oriented_box(
        vec3(-0.30, -0.31, 0.86),
        vec3(0.28, 0.20, 0.54),
        Quat::IDENTITY,
        metal,
    );
    body.add_oriented_box(
        vec3(-0.30, -0.205, 0.86),
        vec3(0.23, 0.035, 0.48),
        Quat::IDENTITY,
        metal_light,
    );
    body.add_oriented_box(
        vec3(-0.19, -0.29, 1.18),
        vec3(0.24, 0.16, 0.45),
        Quat::IDENTITY,
        wood,
    );
    body.add_oriented_box(
        vec3(-0.19, -0.205, 1.18),
        vec3(0.20, 0.035, 0.37),
        Quat::IDENTITY,
        wood_light,
    );
    body.add_oriented_box(
        vec3(-0.11, -0.24, 1.50),
        vec3(0.055, 0.055, 0.55),
        Quat::IDENTITY,
        metal_light,
    );
    body.add_oriented_box(
        vec3(-0.11, -0.205, 1.35),
        vec3(0.055, 0.045, 0.36),
        Quat::IDENTITY,
        metal,
    );
    body.add_oriented_box(
        vec3(-0.45, -0.32, 0.53),
        vec3(0.31, 0.18, 0.34),
        Quat::from_rotation_y(-0.12),
        wood,
    );
    body.add_oriented_box(
        vec3(-0.31, -0.49, 0.87),
        vec3(0.17, 0.34, 0.18),
        Quat::from_rotation_x(-0.16),
        metal,
    );
    body.add_oriented_box(
        vec3(-0.43, -0.48, 0.72),
        vec3(0.13, 0.31, 0.16),
        Quat::from_rotation_x(-0.20),
        glove,
    );
    body.add_oriented_box(
        vec3(-0.28, -0.17, 0.76),
        vec3(0.05, 0.09, 0.08),
        Quat::IDENTITY,
        metal,
    );
    body.add_oriented_box(
        vec3(-0.11, -0.17, 1.59),
        vec3(0.035, 0.10, 0.04),
        Quat::IDENTITY,
        metal,
    );

    body.add_oriented_box(
        vec3(-0.16, -0.40, 1.12),
        vec3(0.20, 0.16, 0.22),
        Quat::from_rotation_y(-0.08),
        glove,
    );
    body.add_oriented_box(
        vec3(-0.38, -0.41, 0.78),
        vec3(0.20, 0.17, 0.22),
        Quat::from_rotation_y(0.10),
        glove,
    );
    body.add_segment_box(
        vec3(0.17, -0.79, 0.16),
        vec3(-0.16, -0.42, 1.04),
        0.22,
        sleeve,
    );
    body.add_segment_box(
        vec3(-0.66, -0.79, 0.14),
        vec3(-0.38, -0.43, 0.70),
        0.23,
        sleeve,
    );

    let mut flash = MeshBuilder::default();
    let muzzle = vec3(-0.11, -0.24, 1.79);
    flash.add_oriented_box(
        muzzle,
        vec3(0.20, 0.055, 0.28),
        Quat::from_rotation_z(0.35),
        Color::new(1.0, 0.48, 0.03, 0.92),
    );
    flash.add_oriented_box(
        muzzle,
        vec3(0.055, 0.20, 0.28),
        Quat::from_rotation_z(-0.35),
        Color::new(1.0, 0.84, 0.12, 0.96),
    );

    (body.finish(), flash.finish())
}

#[derive(Default)]
struct MeshBuilder {
    vertices: Vec<Vertex>,
    indices: Vec<u16>,
}

impl MeshBuilder {
    fn add_wall(&mut self, center: Vec3, size: Vec3, color: Color) {
        let points = box_points(center, size, 0.0);
        self.add_face([points[4], points[5], points[6], points[7]], color);
        self.add_face(
            [points[1], points[0], points[3], points[2]],
            shade(color, 0.72),
        );
        self.add_face(
            [points[5], points[1], points[2], points[6]],
            shade(color, 0.84),
        );
        self.add_face(
            [points[0], points[4], points[7], points[3]],
            shade(color, 0.62),
        );
    }

    fn add_box(&mut self, center: Vec3, size: Vec3, yaw: f32, color: Color) {
        self.add_oriented_box(center, size, Quat::from_rotation_y(yaw), color);
    }

    fn add_oriented_box(&mut self, center: Vec3, size: Vec3, rotation: Quat, color: Color) {
        let points = oriented_box_points(center, size, rotation);
        self.add_face([points[4], points[5], points[6], points[7]], color);
        self.add_face(
            [points[1], points[0], points[3], points[2]],
            shade(color, 0.72),
        );
        self.add_face(
            [points[5], points[1], points[2], points[6]],
            shade(color, 0.84),
        );
        self.add_face(
            [points[0], points[4], points[7], points[3]],
            shade(color, 0.62),
        );
        self.add_face(
            [points[7], points[6], points[2], points[3]],
            shade(color, 1.18),
        );
        self.add_face(
            [points[0], points[1], points[5], points[4]],
            shade(color, 0.55),
        );
    }

    fn add_segment_box(&mut self, start: Vec3, end: Vec3, thickness: f32, color: Color) {
        let direction = end - start;
        let length = direction.length();
        let rotation = Quat::from_rotation_arc(Vec3::Z, direction / length);
        self.add_oriented_box(
            (start + end) / 2.0,
            vec3(thickness, thickness, length),
            rotation,
            color,
        );
    }

    fn add_face(&mut self, points: [Vec3; 4], color: Color) {
        assert!(self.vertices.len() <= usize::from(u16::MAX) - 4);
        let base = self.vertices.len() as u16;
        self.vertices.extend(
            points
                .into_iter()
                .map(|position| Vertex::new2(position, vec2(position.x, position.z), color)),
        );
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    fn finish(self) -> Mesh {
        Mesh {
            vertices: self.vertices,
            indices: self.indices,
            texture: None,
        }
    }
}

fn box_points(center: Vec3, size: Vec3, yaw: f32) -> [Vec3; 8] {
    oriented_box_points(center, size, Quat::from_rotation_y(yaw))
}

fn oriented_box_points(center: Vec3, size: Vec3, rotation: Quat) -> [Vec3; 8] {
    let half = size / 2.0;
    let local = [
        vec3(-half.x, -half.y, -half.z),
        vec3(half.x, -half.y, -half.z),
        vec3(half.x, half.y, -half.z),
        vec3(-half.x, half.y, -half.z),
        vec3(-half.x, -half.y, half.z),
        vec3(half.x, -half.y, half.z),
        vec3(half.x, half.y, half.z),
        vec3(-half.x, half.y, half.z),
    ];
    local.map(|point| center + rotation * point)
}

fn shade(color: Color, factor: f32) -> Color {
    Color::new(
        (color.r * factor).min(1.0),
        (color.g * factor).min(1.0),
        (color.b * factor).min(1.0),
        color.a,
    )
}

fn panel(x: f32, y: f32, width: f32, height: f32) {
    draw_rectangle(x, y, width, height, Color::new(0.035, 0.045, 0.05, 0.82));
    draw_rectangle_lines(x, y, width, height, 1.0, Color::new(0.42, 0.46, 0.45, 0.9));
}

fn map_point(origin: Vec2, cell: f32, position: Position) -> Vec2 {
    origin + vec2(position.x * cell, position.z * cell)
}

fn center_text(text: &str, y: f32, size: f32, color: Color) {
    let dimensions = measure_text(text, None, size as u16, 1.0);
    draw_text(
        text,
        (screen_width() - dimensions.width) / 2.0,
        y,
        size,
        color,
    );
}
