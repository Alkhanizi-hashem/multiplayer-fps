use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Position {
    pub x: f32,
    pub z: f32,
}

impl Position {
    pub fn distance_squared(self, other: Self) -> f32 {
        let dx = self.x - other.x;
        let dz = self.z - other.z;
        dx * dx + dz * dz
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LevelSpec {
    pub id: u8,
    pub name: &'static str,
    pub size: u16,
    pub seed: u64,
}

pub const fn level_spec(id: u8) -> Option<LevelSpec> {
    match id {
        1 => Some(LevelSpec {
            id,
            name: "Training Grid",
            size: 37,
            seed: 0x4d41_5a45_0001,
        }),
        2 => Some(LevelSpec {
            id,
            name: "Crossroads",
            size: 53,
            seed: 0x4d41_5a45_0002,
        }),
        3 => Some(LevelSpec {
            id,
            name: "Dead End",
            size: 69,
            seed: 0x4d41_5a45_0003,
        }),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct Maze {
    width: u16,
    height: u16,
    walls: Vec<bool>,
    spawn_cells: Vec<(u16, u16)>,
}

impl Maze {
    pub fn for_level(level: u8) -> Option<Self> {
        let spec = level_spec(level)?;
        Some(Self::generate(spec.size, spec.seed))
    }

    fn generate(size: u16, seed: u64) -> Self {
        let logical_size = (size - 1) / 4;
        let mut walls = vec![true; usize::from(size) * usize::from(size)];
        let mut visited = vec![false; usize::from(logical_size) * usize::from(logical_size)];
        let mut stack = vec![(0_u16, 0_u16)];
        let mut rng = Lcg::new(seed);
        visited[0] = true;
        carve_room(&mut walls, size, 0, 0);

        while let Some(&(cell_x, cell_z)) = stack.last() {
            let mut neighbors = [(0_u16, 0_u16); 4];
            let mut count = 0;
            for (dx, dz) in [(1_i16, 0_i16), (-1, 0), (0, 1), (0, -1)] {
                let nx = cell_x as i16 + dx;
                let nz = cell_z as i16 + dz;
                if nx >= 0 && nz >= 0 && nx < logical_size as i16 && nz < logical_size as i16 {
                    let index = nz as usize * usize::from(logical_size) + nx as usize;
                    if !visited[index] {
                        neighbors[count] = (nx as u16, nz as u16);
                        count += 1;
                    }
                }
            }

            if count == 0 {
                stack.pop();
                continue;
            }

            let next = neighbors[rng.next_usize(count)];
            carve_connection(&mut walls, size, (cell_x, cell_z), next);
            carve_room(&mut walls, size, next.0, next.1);
            visited[usize::from(next.1) * usize::from(logical_size) + usize::from(next.0)] = true;
            stack.push(next);
        }

        let mut spawn_cells = Vec::new();
        for z in 1..size - 1 {
            for x in 1..size - 1 {
                let index = usize::from(z) * usize::from(size) + usize::from(x);
                if !walls[index]
                    && !walls[index - 1]
                    && !walls[index + 1]
                    && !walls[index - usize::from(size)]
                    && !walls[index + usize::from(size)]
                {
                    spawn_cells.push((x, z));
                }
            }
        }
        for z in 1..size - 1 {
            for x in 1..size - 1 {
                let index = usize::from(z) * usize::from(size) + usize::from(x);
                if !walls[index] && !spawn_cells.contains(&(x, z)) {
                    spawn_cells.push((x, z));
                }
            }
        }

        Self {
            width: size,
            height: size,
            walls,
            spawn_cells,
        }
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    pub fn is_wall(&self, x: i32, z: i32) -> bool {
        if x < 0 || z < 0 || x >= i32::from(self.width) || z >= i32::from(self.height) {
            return true;
        }
        self.walls[z as usize * usize::from(self.width) + x as usize]
    }

    pub fn collides_circle(&self, position: Position, radius: f32) -> bool {
        let min_x = (position.x - radius).floor() as i32;
        let max_x = (position.x + radius).floor() as i32;
        let min_z = (position.z - radius).floor() as i32;
        let max_z = (position.z + radius).floor() as i32;

        for z in min_z..=max_z {
            for x in min_x..=max_x {
                if !self.is_wall(x, z) {
                    continue;
                }
                let nearest_x = position.x.clamp(x as f32, x as f32 + 1.0);
                let nearest_z = position.z.clamp(z as f32, z as f32 + 1.0);
                let dx = position.x - nearest_x;
                let dz = position.z - nearest_z;
                if dx * dx + dz * dz < radius * radius {
                    return true;
                }
            }
        }
        false
    }

    pub fn spawn_position(&self, slot: usize) -> Position {
        let stride = 17;
        let cell = self.spawn_cells[(slot * stride) % self.spawn_cells.len()];
        Position {
            x: f32::from(cell.0) + 0.5,
            z: f32::from(cell.1) + 0.5,
        }
    }

    pub fn spawn_angle(&self, slot: usize) -> f32 {
        let position = self.spawn_position(slot);
        let directions = [
            (0.0_f32, 0.0_f32, 1.0_f32),
            (-std::f32::consts::FRAC_PI_2, 1.0, 0.0),
            (std::f32::consts::PI, 0.0, -1.0),
            (std::f32::consts::FRAC_PI_2, -1.0, 0.0),
        ];
        directions
            .into_iter()
            .map(|(angle, dx, dz)| {
                let mut distance = 0.25;
                while distance < 20.0
                    && !self.is_wall(
                        (position.x + dx * distance).floor() as i32,
                        (position.z + dz * distance).floor() as i32,
                    )
                {
                    distance += 0.25;
                }
                (angle, distance)
            })
            .max_by(|left, right| left.1.total_cmp(&right.1))
            .map_or(0.0, |(angle, _)| angle)
    }

    pub fn dead_end_count(&self) -> usize {
        let mut count = 0;
        let logical_size = (self.width - 1) / 4;
        for cell_z in 0..logical_size {
            for cell_x in 0..logical_size {
                let x = 1 + cell_x * 4;
                let z = 1 + cell_z * 4;
                let exits = [
                    !self.is_wall(i32::from(x) + 3, i32::from(z)),
                    !self.is_wall(i32::from(x) - 1, i32::from(z)),
                    !self.is_wall(i32::from(x), i32::from(z) + 3),
                    !self.is_wall(i32::from(x), i32::from(z) - 1),
                ]
                .into_iter()
                .filter(|open| *open)
                .count();
                count += usize::from(exits == 1);
            }
        }
        count
    }

    pub fn is_connected(&self) -> bool {
        let start = self.spawn_cells[0];
        let mut seen = vec![false; self.walls.len()];
        let mut queue = VecDeque::from([start]);
        seen[usize::from(start.1) * usize::from(self.width) + usize::from(start.0)] = true;

        while let Some((x, z)) = queue.pop_front() {
            for (dx, dz) in [(1_i32, 0_i32), (-1, 0), (0, 1), (0, -1)] {
                let nx = i32::from(x) + dx;
                let nz = i32::from(z) + dz;
                if self.is_wall(nx, nz) {
                    continue;
                }
                let index = nz as usize * usize::from(self.width) + nx as usize;
                if !seen[index] {
                    seen[index] = true;
                    queue.push_back((nx as u16, nz as u16));
                }
            }
        }

        self.walls
            .iter()
            .zip(seen)
            .all(|(wall, visited)| *wall || visited)
    }
}

fn carve_room(walls: &mut [bool], size: u16, cell_x: u16, cell_z: u16) {
    let origin_x = 1 + cell_x * 4;
    let origin_z = 1 + cell_z * 4;
    for z in origin_z..origin_z + 3 {
        for x in origin_x..origin_x + 3 {
            walls[usize::from(z) * usize::from(size) + usize::from(x)] = false;
        }
    }
}

fn carve_connection(walls: &mut [bool], size: u16, from: (u16, u16), to: (u16, u16)) {
    let from_x = 1 + from.0 * 4;
    let from_z = 1 + from.1 * 4;
    if to.0 > from.0 {
        for z in from_z..from_z + 3 {
            walls[usize::from(z) * usize::from(size) + usize::from(from_x + 3)] = false;
        }
    } else if to.0 < from.0 {
        for z in from_z..from_z + 3 {
            walls[usize::from(z) * usize::from(size) + usize::from(from_x - 1)] = false;
        }
    } else if to.1 > from.1 {
        for x in from_x..from_x + 3 {
            walls[usize::from(from_z + 3) * usize::from(size) + usize::from(x)] = false;
        }
    } else {
        for x in from_x..from_x + 3 {
            walls[usize::from(from_z - 1) * usize::from(size) + usize::from(x)] = false;
        }
    }
}

struct Lcg(u64);

impl Lcg {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_usize(&mut self, upper: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 32) as usize) % upper
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_levels_are_connected_and_have_safe_spawns() {
        for level in 1..=3 {
            let maze = Maze::for_level(level).unwrap();
            assert!(maze.is_connected());
            for x in 0..maze.width() {
                assert!(maze.is_wall(i32::from(x), 0));
                assert!(maze.is_wall(i32::from(x), i32::from(maze.height() - 1)));
            }
            for z in 0..maze.height() {
                assert!(maze.is_wall(0, i32::from(z)));
                assert!(maze.is_wall(i32::from(maze.width() - 1), i32::from(z)));
            }
            for slot in 0..32 {
                assert!(!maze.collides_circle(maze.spawn_position(slot), 0.2));
                assert!(maze.spawn_angle(slot).is_finite());
            }
        }
    }

    #[test]
    fn difficulty_increases_by_size_and_dead_ends() {
        let levels: Vec<_> = (1..=3).map(|id| Maze::for_level(id).unwrap()).collect();
        assert!(levels[0].width() < levels[1].width());
        assert!(levels[1].width() < levels[2].width());
        assert!(levels[0].dead_end_count() < levels[1].dead_end_count());
        assert!(levels[1].dead_end_count() < levels[2].dead_end_count());
    }
}
