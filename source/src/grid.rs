//! Where the pictures of the picker are, and how the arrows move among them: only numbers, no
//! drawing and no keys, so that it can be tested by itself.
//!
//! The grid is four characters wide. Each group has its name above it and begins a new row, so a
//! group's last row may be short. Characters are counted through all groups, from 0.

// The measures, from the mock-up: a group's name, a character's tile, the space above and below a
// group's tiles, and the height of what is seen at once (two groups' names and three rows).
pub const COLUMNS: usize = 4;
pub const HEAD_H: i32 = 30;
pub const TILE_W: i32 = 94;
pub const TILE_H: i32 = 101;
const PAD: i32 = 2;
pub const VIEW_H: i32 = 372;
/// Page Up and Page Down: as many rows as are seen whole.
const PAGE: usize = 3;

/// A row of tiles.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Row {
    /// The group it is of, and whether it is that group's first (the name is above it then).
    pub group: usize,
    pub first: bool,
    /// Its first character, and how many it has (1 to 4).
    pub from: usize,
    pub count: usize,
    /// Its top, from the top of the whole list.
    pub y: i32,
}

impl Row {
    /// The top of the group's name if it is above this row, else of the row.
    pub fn top(&self) -> i32 {
        if self.first { self.y - PAD - HEAD_H } else { self.y }
    }
}

pub struct Grid {
    pub rows: Vec<Row>,
    pub height: i32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Move {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    /// To the first character of the group before, or of the next.
    GroupBefore,
    GroupAfter,
}

impl Grid {
    /// The grid of groups with so many characters each (one with none takes no room).
    pub fn new(groups: &[usize]) -> Grid {
        let (mut rows, mut y, mut from) = (Vec::new(), 0, 0);
        for (group, &n) in groups.iter().enumerate().filter(|g| *g.1 != 0) {
            y += HEAD_H + PAD;
            for start in (0..n).step_by(COLUMNS) {
                let count = (n - start).min(COLUMNS);
                rows.push(Row { group, first: start == 0, from, count, y });
                from += count;
                y += TILE_H;
            }
            y += PAD;
        }
        Grid { rows, height: y }
    }

    /// How many characters there are.
    pub fn len(&self) -> usize {
        self.rows.last().map_or(0, |r| r.from + r.count)
    }

    /// The number of the row a character is in.
    fn row_of(&self, at: usize) -> usize {
        self.rows.partition_point(|r| r.from <= at).saturating_sub(1)
    }

    /// The column a character is in.
    pub fn column(&self, at: usize) -> usize {
        self.rows.get(self.row_of(at)).map_or(0, |r| at.saturating_sub(r.from).min(r.count - 1))
    }

    /// One move from the character `at`. `column` is the one last moved to sideways: Up and Down
    /// keep to it, so a short row on the way does not pull the rest to the left. Left and Right go
    /// on through rows and groups. At either end nothing moves.
    pub fn step(&self, at: usize, column: usize, go: Move) -> (usize, usize) {
        let (Some(last), Some(last_row)) = (self.len().checked_sub(1), self.rows.len().checked_sub(1)) else { return (0, 0) };
        let at = at.min(last);
        let row = self.row_of(at);
        let group = self.rows.get(row).map_or(0, |r| r.group);
        let sideways = |to: usize| (to, self.column(to));
        let to_row = |to: usize| match self.rows.get(to) {
            Some(r) if to != row => (r.from + column.min(r.count - 1), column),
            _ => (at, column),
        };
        match go {
            Move::Left => sideways(at.saturating_sub(1)),
            Move::Right => sideways((at + 1).min(last)),
            Move::Up => to_row(row.saturating_sub(1)),
            Move::Down => to_row((row + 1).min(last_row)),
            Move::PageUp => to_row(row.saturating_sub(PAGE)),
            Move::PageDown => to_row((row + PAGE).min(last_row)),
            // From the first group: to its own first character.
            Move::GroupBefore => sideways(self.rows.iter().rev().find(|r| r.first && r.group < group).map_or(0, |r| r.from)),
            Move::GroupAfter => self.rows.iter().find(|r| r.first && r.group > group).map_or((at, column), |r| sideways(r.from)),
        }
    }

    /// How far down the list is moved so that the character `at` is seen whole, with its group's
    /// name if it is in the group's first row: from `scroll`, no further than needed, and going
    /// down so that a row or a name is at the very top. `to_top`: its row is put at the top.
    pub fn follow(&self, at: usize, scroll: i32, to_top: bool) -> i32 {
        let Some(row) = self.rows.get(self.row_of(at)) else { return 0 };
        let (top, bottom) = (row.top(), row.y + TILE_H + PAD);
        let to = if to_top || scroll > top {
            top
        } else if bottom - VIEW_H > scroll {
            self.rows.iter().flat_map(|r| [r.top(), r.y]).find(|y| *y >= bottom - VIEW_H).unwrap_or(top)
        } else {
            scroll
        };
        to.clamp(0, (self.height - VIEW_H).max(0))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub struct Random(pub u64);
    impl Random {
        pub fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 16) as usize % n
        }
    }

    const ALL: [Move; 8] = [Move::Left, Move::Right, Move::Up, Move::Down, Move::PageUp, Move::PageDown, Move::GroupBefore, Move::GroupAfter];

    /// What must hold in every grid: used here on made-up groups and in `ui` on real searches.
    pub fn check(groups: &[usize]) {
        let g = Grid::new(groups);
        let n: usize = groups.iter().sum();
        assert_eq!(g.len(), n);
        if n == 0 {
            assert!(ALL.iter().all(|m| g.step(0, 3, *m) == (0, 0)));
            assert_eq!(g.follow(0, 500, false), 0);
            return;
        }
        // Right goes through everyone, once each; Left the same way back.
        let mut at = (0, 0);
        for i in 0..n {
            assert_eq!(at, (i, g.column(i)));
            at = g.step(at.0, at.1, Move::Right);
        }
        for i in (0..n).rev() {
            assert_eq!(at, (i, g.column(i)));
            at = g.step(at.0, at.1, Move::Left);
        }
        assert_eq!(at, (0, 0));
        let filled: Vec<usize> = groups.iter().enumerate().filter(|g| *g.1 != 0).map(|g| g.0).collect();
        for start in 0..n {
            // Down goes exactly one row further each time, to the last, in the same column where
            // the row has it and else on the row's last; Up the same way back, to the top.
            let column = g.column(start);
            let mut at = (start, column);
            for row in g.row_of(start)..g.rows.len() {
                assert_eq!(at, (g.rows[row].from + column.min(g.rows[row].count - 1), column));
                at = g.step(at.0, at.1, Move::Down);
            }
            for row in (0..g.rows.len()).rev() {
                assert_eq!(at, (g.rows[row].from + column.min(g.rows[row].count - 1), column));
                at = g.step(at.0, at.1, Move::Up);
            }
            // The larger moves end at the first or last row or group too.
            let ends = |m: Move| (0..g.rows.len()).fold((start, 0), |at, _| g.step(at.0, at.1, m)).0;
            assert_eq!(g.row_of(ends(Move::PageUp)), 0);
            assert_eq!(g.row_of(ends(Move::PageDown)), g.rows.len() - 1);
            assert_eq!(ends(Move::GroupBefore), 0);
            assert_eq!(Some(&g.rows[g.row_of(ends(Move::GroupAfter))].group), filled.last());
        }
    }

    #[test]
    fn moves_in_made_up_groups() {
        let mut r = Random(0x1234_5678_9ABC_DEF1);
        check(&[]);
        check(&[0, 0]);
        for n in 1..10 {
            check(&[n]);
            check(&[n, 0, 1, n]);
        }
        for _ in 0..300 {
            let groups: Vec<usize> = (0..1 + r.below(6)).map(|_| r.below(23)).collect();
            check(&groups);
        }
        check(&[5, 6, 70, 150, 88]);
    }

    #[test]
    fn the_chosen_one_is_always_seen_whole() {
        let mut r = Random(0xDEAD_BEEF_0BAD_F00D);
        for _ in 0..200 {
            let groups: Vec<usize> = (0..1 + r.below(6)).map(|_| r.below(40)).collect();
            let g = Grid::new(&groups);
            let (mut at, mut scroll) = ((0, 0), 0);
            for _ in 0..200 {
                let go = ALL[r.below(ALL.len())];
                at = g.step(at.0, at.1, go);
                scroll = g.follow(at.0, scroll, matches!(go, Move::GroupBefore | Move::GroupAfter));
                let Some(row) = g.rows.get(g.row_of(at.0)) else { continue };
                assert!(scroll >= 0 && scroll <= (g.height - VIEW_H).max(0));
                assert!(row.top() >= scroll && row.y + TILE_H <= scroll + VIEW_H, "{groups:?} {at:?} {scroll}");
                // What is seen already does not move.
                assert_eq!(g.follow(at.0, scroll, false), scroll);
            }
        }
    }

    #[test]
    fn a_short_row_does_not_pull_the_column() {
        // Four and one; then a group of four.
        let g = Grid::new(&[5, 4]);
        let at = g.step(2, 2, Move::Down);
        assert_eq!(at, (4, 2));
        assert_eq!(g.step(at.0, at.1, Move::Down), (7, 2));
    }
}
