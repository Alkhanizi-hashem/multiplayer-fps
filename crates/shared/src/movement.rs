use crate::{Maze, Position};
use std::f32::consts::{PI, TAU};

pub const PLAYER_RADIUS: f32 = 0.2;
pub const MOVE_SPEED: f32 = 2.4;
pub const TURN_SPEED: f32 = 2.5;

pub fn normalize_angle(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

pub fn apply_movement(
    maze: &Maze,
    position: &mut Position,
    angle: &mut f32,
    forward: i8,
    strafe: i8,
    turn: f32,
    delta_seconds: f32,
) {
    *angle = normalize_angle(*angle + turn.clamp(-1.0, 1.0) * TURN_SPEED * delta_seconds);
    let forward = f32::from(forward.clamp(-1, 1));
    let strafe = f32::from(strafe.clamp(-1, 1));
    let input_length = (forward * forward + strafe * strafe).sqrt().max(1.0);
    let distance = MOVE_SPEED * delta_seconds / input_length;
    // Camera3D is right-handed: with +Z forward, screen-right is -X.
    let dx = (-angle.sin() * forward - angle.cos() * strafe) * distance;
    let dz = (angle.cos() * forward - angle.sin() * strafe) * distance;

    let candidate_x = Position {
        x: position.x + dx,
        z: position.z,
    };
    if !maze.collides_circle(candidate_x, PLAYER_RADIUS) {
        position.x = candidate_x.x;
    }

    let candidate_z = Position {
        x: position.x,
        z: position.z + dz,
    };
    if !maze.collides_circle(candidate_z, PLAYER_RADIUS) {
        position.z = candidate_z.z;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movement_never_crosses_a_wall() {
        let maze = Maze::for_level(1).unwrap();
        let mut position = maze.spawn_position(0);
        let mut angle = PI;
        for _ in 0..300 {
            apply_movement(&maze, &mut position, &mut angle, 1, 0, 0.0, 1.0 / 60.0);
            assert!(!maze.collides_circle(position, PLAYER_RADIUS));
        }
    }

    #[test]
    fn forward_strafe_and_turn_match_the_right_handed_camera() {
        let maze = Maze::for_level(1).unwrap();
        let start = Position { x: 2.5, z: 2.5 };

        let mut forward_position = start;
        let mut forward_angle = 0.0;
        apply_movement(
            &maze,
            &mut forward_position,
            &mut forward_angle,
            1,
            0,
            0.0,
            1.0 / 60.0,
        );
        assert!(forward_position.z > start.z);

        let mut right_position = start;
        let mut right_angle = 0.0;
        apply_movement(
            &maze,
            &mut right_position,
            &mut right_angle,
            0,
            1,
            0.0,
            1.0 / 60.0,
        );
        assert!(right_position.x < start.x);

        let mut combined_position = start;
        let mut combined_angle = 0.0;
        apply_movement(
            &maze,
            &mut combined_position,
            &mut combined_angle,
            1,
            0,
            1.0,
            1.0 / 60.0,
        );
        assert!(combined_angle > 0.0);
        assert!(combined_position.distance_squared(start) > 0.0);
    }
}
