use crate::Piece;

#[cfg(test)]
const ANCHOR_STRIDE: i32 = 16;

pub const CELLS: [[[(i8, i8); 4]; 4]; 7] = [
    [
        [(0, 0), (1, 0), (2, 0), (3, 0)],
        [(0, 0), (0, 1), (0, 2), (0, 3)],
        [(0, 0), (1, 0), (2, 0), (3, 0)],
        [(0, 0), (0, 1), (0, 2), (0, 3)],
    ],
    [
        [(0, 0), (1, 0), (2, 0), (0, 1)],
        [(0, 0), (0, 1), (0, 2), (1, 2)],
        [(2, 0), (0, 1), (1, 1), (2, 1)],
        [(0, 0), (1, 0), (1, 1), (1, 2)],
    ],
    [
        [(0, 0), (1, 0), (2, 0), (2, 1)],
        [(0, 0), (1, 0), (0, 1), (0, 2)],
        [(0, 0), (0, 1), (1, 1), (2, 1)],
        [(1, 0), (1, 1), (0, 2), (1, 2)],
    ],
    [
        [(0, 0), (1, 0), (0, 1), (1, 1)],
        [(0, 0), (1, 0), (0, 1), (1, 1)],
        [(0, 0), (1, 0), (0, 1), (1, 1)],
        [(0, 0), (1, 0), (0, 1), (1, 1)],
    ],
    [
        [(0, 0), (1, 0), (1, 1), (2, 1)],
        [(1, 0), (0, 1), (1, 1), (0, 2)],
        [(0, 0), (1, 0), (1, 1), (2, 1)],
        [(1, 0), (0, 1), (1, 1), (0, 2)],
    ],
    [
        [(0, 0), (1, 0), (2, 0), (1, 1)],
        [(0, 0), (0, 1), (1, 1), (0, 2)],
        [(1, 0), (0, 1), (1, 1), (2, 1)],
        [(1, 0), (0, 1), (1, 1), (1, 2)],
    ],
    [
        [(1, 0), (2, 0), (0, 1), (1, 1)],
        [(0, 0), (0, 1), (1, 1), (1, 2)],
        [(1, 0), (2, 0), (0, 1), (1, 1)],
        [(0, 0), (0, 1), (1, 1), (1, 2)],
    ],
];
pub(crate) const MAX_X: [[i8; 4]; 7] = [
    [6, 9, 6, 9],
    [7, 8, 7, 8],
    [7, 8, 7, 8],
    [8, 8, 8, 8],
    [7, 8, 7, 8],
    [7, 8, 7, 8],
    [7, 8, 7, 8],
];
pub(crate) const MAX_Y: [[i8; 4]; 7] = [
    [0, 3, 0, 3],
    [1, 2, 1, 2],
    [1, 2, 1, 2],
    [1, 1, 1, 1],
    [1, 2, 1, 2],
    [1, 2, 1, 2],
    [1, 2, 1, 2],
];
const JLSTZ_CW: [[(i8, i8); 5]; 4] = [
    [(1, -1), (0, -1), (0, 0), (1, -3), (0, -3)],
    [(-1, 0), (0, 0), (0, -1), (-1, 2), (0, 2)],
    [(0, 0), (1, 0), (1, 1), (0, -2), (1, -2)],
    [(0, 1), (-1, 1), (-1, 0), (0, 3), (-1, 3)],
];
const JLSTZ_CCW: [[(i8, i8); 5]; 4] = [
    [(0, -1), (1, -1), (1, 0), (0, -3), (1, -3)],
    [(-1, 1), (0, 1), (0, 0), (-1, 3), (0, 3)],
    [(1, 0), (0, 0), (0, 1), (1, -2), (0, -2)],
    [(0, 0), (-1, 0), (-1, -1), (0, 2), (-1, 2)],
];
const I_CW: [[(i8, i8); 5]; 4] = [
    [(2, -2), (0, -2), (3, -2), (0, -3), (3, 0)],
    [(-2, 1), (-3, 1), (0, 1), (-3, 3), (0, 0)],
    [(1, -1), (3, -1), (0, -1), (3, 0), (0, -3)],
    [(-1, 2), (0, 2), (-3, 2), (0, 0), (-3, 3)],
];
const I_CCW: [[(i8, i8); 5]; 4] = [
    [(1, -2), (0, -2), (3, -2), (0, 0), (3, -3)],
    [(-2, 2), (0, 2), (-3, 2), (0, 3), (-3, 0)],
    [(2, -1), (3, -1), (0, -1), (3, -3), (0, 0)],
    [(-1, 1), (-3, 1), (0, 1), (-3, 0), (0, 3)],
];
const HALF: [[(i8, i8); 2]; 4] = [
    [(0, -1), (0, 0)],
    [(-1, 0), (0, 0)],
    [(0, 1), (0, 0)],
    [(1, 0), (0, 0)],
];
const TETRIO_HALF: [[(i8, i8); 6]; 4] = [
    [(0, -1), (0, 0), (1, 0), (-1, 0), (1, -1), (-1, -1)],
    [(-1, 0), (0, 0), (0, 2), (0, 1), (-1, 2), (-1, 1)],
    [(0, 1), (0, 0), (-1, 0), (1, 0), (-1, 1), (1, 1)],
    [(1, 0), (0, 0), (0, 2), (0, 1), (1, 2), (1, 1)],
];
const TETRIO_I_CW: [[(i8, i8); 5]; 4] = [
    [(2, -2), (3, -2), (0, -2), (0, -3), (3, 0)],
    I_CW[1],
    I_CW[2],
    I_CW[3],
];
const TETRIO_I_CCW: [[(i8, i8); 5]; 4] = [
    [(1, -2), (0, -2), (3, -2), (3, -3), (0, 0)],
    [(-2, 2), (-3, 2), (0, 2), (-3, 0), (0, 3)],
    [(2, -1), (0, -1), (3, -1), (0, 0), (3, -3)],
    [(-1, 1), (0, 1), (-3, 1), (0, 3), (-3, 0)],
];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Placement {
    pub piece: Piece,
    pub orientation: u8,
    pub x: i8,
    pub y: i8,
    pub board: u64,
    pub raw_board: u64,
    pub cells: u64,
}

#[cfg(test)]
#[inline]
fn collides(board: u64, p: Piece, o: u8, x: i8, y: i8, height: u8) -> bool {
    if x < 0 || x > MAX_X[p as usize][o as usize] || y < 0 || y > height as i8 + 1 {
        return true;
    }
    for &(dx, dy) in &CELLS[p as usize][o as usize] {
        let xx = x + dx;
        let yy = y + dy;
        if !(0..10).contains(&xx) || yy < 0 {
            return true;
        }
        if yy < height as i8 && board & (1u64 << (yy as u32 * 10 + xx as u32)) != 0 {
            return true;
        }
    }
    false
}
const CELL_MASK_ORIGIN: [[u64; 4]; 7] = {
    let mut table = [[0u64; 4]; 7];
    let mut p = 0usize;
    while p < 7 {
        let mut o = 0usize;
        while o < 4 {
            let mut bits = 0u64;
            let mut k = 0usize;
            while k < 4 {
                let (dx, dy) = CELLS[p][o][k];
                bits |= 1u64 << (dy as u32 * 10 + dx as u32);
                k += 1;
            }
            table[p][o] = bits;
            o += 1;
        }
        p += 1;
    }
    table
};

const CELL_OFFSETS_10: [[[u32; 4]; 4]; 7] = {
    let mut table = [[[0u32; 4]; 4]; 7];
    let mut p = 0usize;
    while p < 7 {
        let mut o = 0usize;
        while o < 4 {
            let mut k = 0usize;
            while k < 4 {
                let (dx, dy) = CELLS[p][o][k];
                table[p][o][k] = dy as u32 * 10 + dx as u32;
                k += 1;
            }
            o += 1;
        }
        p += 1;
    }
    table
};


#[inline]
pub(crate) fn place_bits(p: Piece, o: u8, x: i8, y: i8) -> u64 {
    debug_assert!((0..10).contains(&x) && y >= 0);
    CELL_MASK_ORIGIN[p as usize][o as usize] << (y as u32 * 10 + x as u32)
}


#[path = "movement_exact.rs"]
mod exact;
#[path = "movement_stride10.rs"]
mod stride10;
#[path = "movement_anchor.rs"]
mod anchor;

pub use anchor::{reachable_placements, reachable_placements_with_physics};
pub(crate) use anchor::reachable_placements_into_filtered;
#[cfg(test)]
pub(crate) use anchor::{
    reachable_placements_bfs, reachable_placements_linear_reference, valid_anchor_masks,
};
pub use exact::{reachable_exact_locked, tspin_kind_exact};
#[cfg(test)]
pub(crate) use exact::raw_kicks;
