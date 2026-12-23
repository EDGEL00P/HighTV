//! The 2048 widget's rules: a 4x4 board, one move per D-pad press.

const SIDE: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

impl Dir {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            _ => None,
        }
    }

    /// Board index of position `at` in `line`, counted from the edge the tiles
    /// move towards.
    fn index(self, line: usize, at: usize) -> usize {
        match self {
            Self::Left => line * SIDE + at,
            Self::Right => line * SIDE + SIDE - 1 - at,
            Self::Up => at * SIDE + line,
            Self::Down => (SIDE - 1 - at) * SIDE + line,
        }
    }
}

/// SplitMix64: a well-mixed value from any seed.
pub fn split_mix(seed: u64) -> u64 {
    let mut x = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Slide one line towards index 0; each tile merges at most once. Returns the
/// new line and the points gained.
fn slide(line: [u32; SIDE]) -> ([u32; SIDE], u32) {
    let mut out = [0; SIDE];
    let (mut len, mut gained, mut open) = (0, 0, false);
    for tile in line.into_iter().filter(|&tile| tile != 0) {
        if open && out[len - 1] == tile {
            out[len - 1] = tile * 2;
            gained += tile * 2;
            open = false;
        } else {
            out[len] = tile;
            len += 1;
            open = true;
        }
    }
    (out, gained)
}

/// Rows left to right, top to bottom; 0 is an empty cell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Game {
    pub cells: [u32; SIDE * SIDE],
    pub score: u32,
    seed: u64,
}

impl Game {
    pub fn new(seed: u64) -> Self {
        let mut game = Self {
            seed,
            ..Self::default()
        };
        game.spawn();
        game.spawn();
        game
    }

    /// Put a 2 (nine times in ten) or a 4 on a random empty cell.
    fn spawn(&mut self) {
        let empty: Vec<usize> = (0..self.cells.len())
            .filter(|&i| self.cells[i] == 0)
            .collect();
        if empty.is_empty() {
            return;
        }
        self.seed = split_mix(self.seed);
        let at = empty[(self.seed % empty.len() as u64) as usize];
        self.cells[at] = if (self.seed >> 32).is_multiple_of(10) { 4 } else { 2 };
    }

    /// Move every tile; a move that changes the board spawns a new one.
    pub fn play(&mut self, dir: Dir) -> bool {
        let before = self.cells;
        for line in 0..SIDE {
            let (slid, gained) = slide(std::array::from_fn(|at| before[dir.index(line, at)]));
            for (at, tile) in slid.into_iter().enumerate() {
                self.cells[dir.index(line, at)] = tile;
            }
            self.score += gained;
        }
        let moved = self.cells != before;
        if moved {
            self.spawn();
        }
        moved
    }

    /// No empty cell and no two equal neighbours.
    pub fn is_over(&self) -> bool {
        (0..self.cells.len()).all(|i| {
            let tile = self.cells[i];
            tile != 0
                && (i % SIDE == SIDE - 1 || self.cells[i + 1] != tile)
                && (i + SIDE >= self.cells.len() || self.cells[i + SIDE] != tile)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(cells: [u32; 16]) -> Game {
        Game {
            cells,
            ..Game::default()
        }
    }

    #[test]
    fn lines_slide_and_merge_once() {
        assert_eq!(slide([0, 2, 0, 2]), ([4, 0, 0, 0], 4));
        assert_eq!(slide([2, 2, 2, 2]), ([4, 4, 0, 0], 8));
        assert_eq!(slide([4, 4, 8, 0]), ([8, 8, 0, 0], 8));
        assert_eq!(slide([2, 2, 2, 0]), ([4, 2, 0, 0], 4));
        assert_eq!(slide([2, 4, 2, 4]), ([2, 4, 2, 4], 0));
    }

    #[test]
    fn every_direction_moves_towards_its_edge() {
        #[rustfmt::skip]
        let start = [
            2, 0, 0, 2,
            0, 0, 0, 0,
            0, 0, 0, 0,
            2, 0, 0, 0,
        ];
        for (dir, merged, kept) in [
            (Dir::Left, (0, 4), (12, 2)),
            (Dir::Right, (3, 4), (15, 2)),
            (Dir::Up, (0, 4), (3, 2)),
            (Dir::Down, (12, 4), (15, 2)),
        ] {
            let mut played = game(start);
            assert!(played.play(dir), "{dir:?}");
            assert_eq!(played.score, 4, "{dir:?}");
            assert_eq!(played.cells[merged.0], merged.1, "{dir:?}");
            assert_eq!(played.cells[kept.0], kept.1, "{dir:?}");
            // The two survivors plus the spawn.
            assert_eq!(played.cells.iter().filter(|&&t| t != 0).count(), 3);
        }
    }

    #[test]
    fn a_blocked_move_spawns_nothing() {
        let mut played = game([2, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let before = played;
        assert!(!played.play(Dir::Left));
        assert!(!played.play(Dir::Up));
        assert_eq!(played, before);
    }

    #[test]
    fn spawns_fill_only_empty_cells_with_twos_and_fours() {
        let (mut fours, mut seen) = (0, [false; 16]);
        for seed in 0..1000 {
            let started = Game::new(seed);
            let tiles: Vec<u32> = started.cells.into_iter().filter(|&t| t != 0).collect();
            assert_eq!(tiles.len(), 2);
            assert!(tiles.iter().all(|&t| t == 2 || t == 4));
            fours += tiles.iter().filter(|&&t| t == 4).count();
            for (at, &tile) in started.cells.iter().enumerate() {
                seen[at] |= tile != 0;
            }
        }
        assert!((100..300).contains(&fours), "{fours} of 2000");
        assert_eq!(seen, [true; 16]);
        let mut full = game([8; 16]);
        full.spawn();
        assert_eq!(full.cells, [8; 16]);
        let mut one = game([8; 16]);
        one.cells[9] = 0;
        one.spawn();
        assert!(one.cells[9] == 2 || one.cells[9] == 4);
    }

    #[test]
    fn over_only_when_full_with_no_pair() {
        #[rustfmt::skip]
        let stuck = [
            2, 4, 2, 4,
            4, 2, 4, 2,
            2, 4, 2, 4,
            4, 2, 4, 2,
        ];
        assert!(game(stuck).is_over());
        let mut empty = game(stuck);
        empty.cells[5] = 0;
        assert!(!empty.is_over());
        let mut row_pair = game(stuck);
        row_pair.cells[15] = 4;
        assert!(!row_pair.is_over());
        let mut column_pair = game(stuck);
        column_pair.cells[11] = 2;
        column_pair.cells[10] = 8;
        assert!(!column_pair.is_over());
        // A row's last cell and the next row's first are not neighbours.
        let mut wrapped = game(stuck);
        wrapped.cells[3] = 16;
        wrapped.cells[4] = 16;
        assert!(wrapped.is_over());
    }
}
