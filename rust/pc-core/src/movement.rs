#[cfg(test)]
use std::collections::HashSet;

use crate::board::{FULL_ROW, board_mask, normalize_after_placement};
use crate::{Physics, Piece};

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

const fn stride10_bounds(max_x: i8, max_y: i8) -> u64 {
    if max_y < 0 {
        return 0;
    }
    let row = (1u64 << (max_x as u32 + 1)) - 1;
    let mut out = 0u64;
    let mut y = 0i8;
    while y <= max_y {
        out |= row << (y as u32 * 10);
        y += 1;
    }
    out
}

// Precomputed stride-10 masks for height = 2, 3, 4 (index = height - 2).
const BOUNDS10: [[[u64; 4]; 7]; 3] = {
    let mut table = [[[0u64; 4]; 7]; 3];
    let mut hi = 0usize;
    while hi < 3 {
        let max_y = (hi as i8 + 2) + 1;
        let mut p = 0usize;
        while p < 7 {
            let mut o = 0usize;
            while o < 4 {
                table[hi][p][o] = stride10_bounds(MAX_X[p][o], max_y);
                o += 1;
            }
            p += 1;
        }
        hi += 1;
    }
    table
};

const INSIDE10: [[[u64; 4]; 7]; 3] = {
    let mut table = [[[0u64; 4]; 7]; 3];
    let mut hi = 0usize;
    while hi < 3 {
        let h = hi as i8 + 2;
        let mut p = 0usize;
        while p < 7 {
            let mut o = 0usize;
            while o < 4 {
                table[hi][p][o] = stride10_bounds(MAX_X[p][o], h - 1 - MAX_Y[p][o]);
                o += 1;
            }
            p += 1;
        }
        hi += 1;
    }
    table
};

const ALL_6ROWS: u64 = (1u64 << 60) - 1;
const COL0_6ROWS: u64 = 1 | (1 << 10) | (1 << 20) | (1 << 30) | (1 << 40) | (1 << 50);
const NOT_COL0_6ROWS: u64 = ALL_6ROWS & !COL0_6ROWS;
const NOT_COL9_6ROWS: u64 = ALL_6ROWS & !(COL0_6ROWS << 9);

// Source column mask for horizontal kick offset dx in -3..=3 (index = dx + 3)
// preventing row-boundary wraparound in stride-10 layout.
const SRC_X_MASK_6ROWS: [u64; 7] = {
    let mut table = [0u64; 7];
    let mut idx = 0usize;
    while idx < 7 {
        let dx = idx as i32 - 3;
        let row_mask: u64 = if dx >= 0 {
            (1u64 << (10 - dx as u32)) - 1
        } else {
            ((1u64 << 10) - 1) & !((1u64 << (-dx) as u32) - 1)
        };
        let mut out = 0u64;
        let mut y = 0u32;
        while y < 6 {
            out |= row_mask << (y * 10);
            y += 1;
        }
        table[idx] = out;
        idx += 1;
    }
    table
};

const XY_LUT_40: [(i8, i8); 40] = {
    let mut table = [(0i8, 0i8); 40];
    let mut i = 0usize;
    while i < 40 {
        table[i] = ((i % 10) as i8, (i / 10) as i8);
        i += 1;
    }
    table
};

const fn stride10_bounds_u128(max_x: i8, max_y: i8) -> u128 {
    if max_y < 0 {
        return 0;
    }
    let row = (1u128 << (max_x as u32 + 1)) - 1;
    let mut out = 0u128;
    let mut y = 0i8;
    while y <= max_y {
        out |= row << (y as u32 * 10);
        y += 1;
    }
    out
}

// Precomputed stride-10 masks for height = 5, 6 (index = height - 5; <= 80 bits).
const BOUNDS10_LARGE: [[[u128; 4]; 7]; 2] = {
    let mut table = [[[0u128; 4]; 7]; 2];
    let mut hi = 0usize;
    while hi < 2 {
        let max_y = (hi as i8 + 5) + 1;
        let mut p = 0usize;
        while p < 7 {
            let mut o = 0usize;
            while o < 4 {
                table[hi][p][o] = stride10_bounds_u128(MAX_X[p][o], max_y);
                o += 1;
            }
            p += 1;
        }
        hi += 1;
    }
    table
};

const INSIDE10_LARGE: [[[u128; 4]; 7]; 2] = {
    let mut table = [[[0u128; 4]; 7]; 2];
    let mut hi = 0usize;
    while hi < 2 {
        let h = hi as i8 + 5;
        let mut p = 0usize;
        while p < 7 {
            let mut o = 0usize;
            while o < 4 {
                table[hi][p][o] = stride10_bounds_u128(MAX_X[p][o], h - 1 - MAX_Y[p][o]);
                o += 1;
            }
            p += 1;
        }
        hi += 1;
    }
    table
};

const ALL_8ROWS: u128 = (1u128 << 80) - 1;
const COL0_8ROWS: u128 = 1
    | (1 << 10)
    | (1 << 20)
    | (1 << 30)
    | (1 << 40)
    | (1 << 50)
    | (1 << 60)
    | (1 << 70);
const NOT_COL0_8ROWS: u128 = ALL_8ROWS & !COL0_8ROWS;
const NOT_COL9_8ROWS: u128 = ALL_8ROWS & !(COL0_8ROWS << 9);

const SRC_X_MASK_8ROWS: [u128; 7] = {
    let mut table = [0u128; 7];
    let mut idx = 0usize;
    while idx < 7 {
        let dx = idx as i32 - 3;
        let row_mask: u128 = if dx >= 0 {
            (1u128 << (10 - dx as u32)) - 1
        } else {
            ((1u128 << 10) - 1) & !((1u128 << (-dx) as u32) - 1)
        };
        let mut out = 0u128;
        let mut y = 0u32;
        while y < 8 {
            out |= row_mask << (y * 10);
            y += 1;
        }
        table[idx] = out;
        idx += 1;
    }
    table
};

const XY_LUT_60: [(i8, i8); 60] = {
    let mut table = [(0i8, 0i8); 60];
    let mut i = 0usize;
    while i < 60 {
        table[i] = ((i % 10) as i8, (i / 10) as i8);
        i += 1;
    }
    table
};

#[inline]
pub(crate) fn place_bits(p: Piece, o: u8, x: i8, y: i8) -> u64 {
    debug_assert!((0..10).contains(&x) && y >= 0);
    CELL_MASK_ORIGIN[p as usize][o as usize] << (y as u32 * 10 + x as u32)
}

#[inline]
fn shift_anchor(bits: u128, delta: i32) -> u128 {
    if delta >= 0 {
        bits.checked_shl(delta as u32).unwrap_or(0)
    } else {
        bits.checked_shr((-delta) as u32).unwrap_or(0)
    }
}

#[inline]
fn board_to_anchor_space(board: u64, height: u8) -> u128 {
    let mut out = 0u128;
    for y in 0..height {
        out |= (((board >> (y as u32 * 10)) & FULL_ROW) as u128) << (y as u32 * 16);
    }
    out
}
#[inline]
fn anchor_bounds(max_x: i8, max_y: i8) -> u128 {
    let row = (1u128 << (max_x as u32 + 1)) - 1;
    let mut out = 0u128;
    for y in 0..=max_y {
        out |= row << (y as u32 * 16);
    }
    out
}
pub(crate) fn valid_anchor_masks(board: u64, p: Piece, height: u8) -> ([u128; 4], [u128; 4]) {
    let occupied = board_to_anchor_space(board, height);
    let mut valid = [0u128; 4];
    let mut inside = [0u128; 4];
    let unique_orientations = match p {
        Piece::O => 1usize,
        Piece::I | Piece::S | Piece::Z => 2usize,
        _ => 4usize,
    };
    for o in 0..unique_orientations {
        let bounds = anchor_bounds(MAX_X[p as usize][o], height as i8 + 1);
        let mut blocked = 0u128;
        for &(dx, dy) in &CELLS[p as usize][o] {
            blocked |= shift_anchor(occupied, -(dx as i32 + dy as i32 * ANCHOR_STRIDE));
        }
        valid[o] = bounds & !blocked;
        let max_inside_y = height as i8 - 1 - MAX_Y[p as usize][o];
        if max_inside_y >= 0 {
            inside[o] = anchor_bounds(MAX_X[p as usize][o], max_inside_y);
        }
    }
    if unique_orientations == 1 {
        valid[1] = valid[0];
        valid[2] = valid[0];
        valid[3] = valid[0];
        inside[1] = inside[0];
        inside[2] = inside[0];
        inside[3] = inside[0];
    } else if unique_orientations == 2 {
        valid[2] = valid[0];
        valid[3] = valid[1];
        inside[2] = inside[0];
        inside[3] = inside[1];
    }
    (valid, inside)
}
// Expand only anchors that became reachable in the previous step.  This keeps
// the same movement graph as the fixed-point implementation while avoiding
// repeated rescans of the entire reached set.
pub(crate) fn add_rotation_frontier(
    p: Piece,
    frontier: &[u128; 4],
    reach: &[u128; 4],
    valid: &[u128; 4],
    physics: Physics,
) -> [u128; 4] {
    let mut out = [0u128; 4];
    if p == Piece::O {
        return out;
    }
    for o in 0..4usize {
        if frontier[o] == 0 {
            continue;
        }
        for dir in [1i8, -1, 2] {
            let no = ((o as i8
                + if dir == 2 {
                    2
                } else if dir == 1 {
                    1
                } else {
                    3
                })
                & 3) as usize;
            let mut remaining = frontier[o];
            if dir == 2 {
                let half: &[(i8, i8)] = match physics {
                    Physics::Tetrio if p == Piece::I => &HALF[o],
                    Physics::Jstris => &HALF[o],
                    Physics::Tetrio => &TETRIO_HALF[o],
                };
                for &(dx, dy) in half {
                    let delta = dx as i32 + dy as i32 * ANCHOR_STRIDE;
                    let src_ok = remaining & shift_anchor(valid[no], -delta);
                    if src_ok != 0 {
                        out[no] |= shift_anchor(src_ok, delta) & !reach[no];
                        remaining &= !src_ok;
                        if remaining == 0 {
                            break;
                        }
                    }
                }
            } else {
                let kicks = &if p == Piece::I {
                    match physics {
                        Physics::Jstris => {
                            if dir == 1 {
                                I_CW
                            } else {
                                I_CCW
                            }
                        }
                        Physics::Tetrio => {
                            if dir == 1 {
                                TETRIO_I_CW
                            } else {
                                TETRIO_I_CCW
                            }
                        }
                    }
                } else if dir == 1 {
                    JLSTZ_CW
                } else {
                    JLSTZ_CCW
                };
                for &(dx, dy) in &kicks[o] {
                    let delta = dx as i32 + dy as i32 * ANCHOR_STRIDE;
                    let src_ok = remaining & shift_anchor(valid[no], -delta);
                    if src_ok != 0 {
                        out[no] |= shift_anchor(src_ok, delta) & !reach[no];
                        remaining &= !src_ok;
                        if remaining == 0 {
                            break;
                        }
                    }
                }
            }
        }
    }
    out
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
struct ExactState {
    o: u8,
    x: i8,
    y: i8,
}

// SFinder cover checks exact locks in the SRS-origin coordinate system.  Keep
// this separate from the bounding-box representation used by the fast PC
// vector solver so cover kick priorities are reproduced without touching the
// real-time hot path.
const ORIGIN_SPAWN: [[(i8, i8); 4]; 7] = [
    [(0, 0), (-1, 0), (1, 0), (2, 0)],  // I
    [(0, 0), (-1, 0), (1, 0), (-1, 1)], // J
    [(0, 0), (-1, 0), (1, 0), (1, 1)],  // L
    [(0, 0), (1, 0), (0, 1), (1, 1)],   // O
    [(0, 0), (-1, 0), (0, 1), (1, 1)],  // S
    [(0, 0), (-1, 0), (1, 0), (0, 1)],  // T
    [(0, 0), (1, 0), (0, 1), (-1, 1)],  // Z
];

const fn rotate_origin_cell((x, y): (i8, i8), o: usize) -> (i8, i8) {
    match o & 3 {
        0 => (x, y),
        1 => (y, -x),
        2 => (-x, -y),
        _ => (-y, x),
    }
}

const fn build_origin_cells() -> [[[(i8, i8); 4]; 4]; 7] {
    let mut out = [[[(0, 0); 4]; 4]; 7];
    let mut p = 0;
    while p < 7 {
        let mut o = 0;
        while o < 4 {
            let mut i = 0;
            while i < 4 {
                out[p][o][i] = rotate_origin_cell(ORIGIN_SPAWN[p][i], o);
                i += 1;
            }
            o += 1;
        }
        p += 1;
    }
    out
}

const ORIGIN_CELLS: [[[(i8, i8); 4]; 4]; 7] = build_origin_cells();

const fn build_origin_bounds() -> [[(i8, i8, i8, i8); 4]; 7] {
    let mut out = [[(0, 0, 0, 0); 4]; 7];
    let mut p = 0;
    while p < 7 {
        let mut o = 0;
        while o < 4 {
            let mut min_x = 99;
            let mut max_x = -99;
            let mut min_y = 99;
            let mut max_y = -99;
            let mut i = 0;
            while i < 4 {
                let (x, y) = ORIGIN_CELLS[p][o][i];
                if x < min_x {
                    min_x = x;
                }
                if x > max_x {
                    max_x = x;
                }
                if y < min_y {
                    min_y = y;
                }
                if y > max_y {
                    max_y = y;
                }
                i += 1;
            }
            out[p][o] = (min_x, max_x, min_y, max_y);
            o += 1;
        }
        p += 1;
    }
    out
}

const ORIGIN_BOUNDS: [[(i8, i8, i8, i8); 4]; 7] = build_origin_bounds();

#[inline]
fn origin_pos(p: Piece, o: u8, i: usize) -> (i8, i8) {
    ORIGIN_CELLS[p as usize][(o & 3) as usize][i]
}
#[inline]
fn origin_bounds(p: Piece, o: u8) -> (i8, i8, i8, i8) {
    ORIGIN_BOUNDS[p as usize][(o & 3) as usize]
}
#[inline]
fn origin_collides(board: u64, p: Piece, o: u8, x: i8, y: i8, height: u8) -> bool {
    for i in 0..4 {
        let (dx, dy) = origin_pos(p, o, i);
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
#[inline]
fn origin_mask(p: Piece, o: u8, x: i8, y: i8, height: u8) -> Option<u64> {
    let mut m = 0u64;
    for i in 0..4 {
        let (dx, dy) = origin_pos(p, o, i);
        let xx = x + dx;
        let yy = y + dy;
        if !(0..10).contains(&xx) || yy < 0 || yy >= height as i8 {
            return None;
        }
        m |= 1u64 << (yy as u32 * 10 + xx as u32);
    }
    Some(m)
}

const RAW_J_CW: [[(i8, i8); 5]; 4] = [
    [(0, 0), (-1, 0), (-1, 1), (0, -2), (-1, -2)],
    [(0, 0), (1, 0), (1, -1), (0, 2), (1, 2)],
    [(0, 0), (1, 0), (1, 1), (0, -2), (1, -2)],
    [(0, 0), (-1, 0), (-1, -1), (0, 2), (-1, 2)],
];
const RAW_J_CCW: [[(i8, i8); 5]; 4] = [
    [(0, 0), (1, 0), (1, 1), (0, -2), (1, -2)],
    [(0, 0), (1, 0), (1, -1), (0, 2), (1, 2)],
    [(0, 0), (-1, 0), (-1, 1), (0, -2), (-1, -2)],
    [(0, 0), (-1, 0), (-1, -1), (0, 2), (-1, 2)],
];
const RAW_J_180_JSTRIS: [[(i8, i8); 2]; 4] = [
    [(0, 0), (0, 1)],
    [(0, 0), (1, 0)],
    [(0, 0), (0, -1)],
    [(0, 0), (-1, 0)],
];
const RAW_J_180_TETRIO: [[(i8, i8); 6]; 4] = [
    [(0, 0), (0, 1), (1, 1), (-1, 1), (1, 0), (-1, 0)],
    [(0, 0), (1, 0), (1, 2), (1, 1), (0, 2), (0, 1)],
    [(0, 0), (0, -1), (-1, -1), (1, -1), (-1, 0), (1, 0)],
    [(0, 0), (-1, 0), (-1, 2), (-1, 1), (0, 2), (0, 1)],
];
const RAW_I_CW: [[(i8, i8); 5]; 4] = [
    [(1, 0), (-1, 0), (2, 0), (-1, -1), (2, 2)],
    [(0, -1), (-1, -1), (2, -1), (-1, 1), (2, -2)],
    [(-1, 0), (1, 0), (-2, 0), (1, 1), (-2, -2)],
    [(0, 1), (1, 1), (-2, 1), (1, -1), (-2, 2)],
];
// tetrio180.properties changes only N -> E in the clockwise I table.
const RAW_I_NE_TETRIO: [(i8, i8); 5] = [(1, 0), (2, 0), (-1, 0), (-1, -1), (2, 2)];
// Exact per-orientation CCW rows from the properties files: NW, EN, SE, WS.
const RAW_I_CCW: [[(i8, i8); 5]; 4] = [
    // N -> W (I.NW)
    [(0, -1), (-1, -1), (2, -1), (-1, 1), (2, -2)],
    // E -> N (I.EN)
    [(-1, 0), (1, 0), (-2, 0), (1, 1), (-2, -2)],
    // S -> E (I.SE)
    [(0, 1), (1, 1), (-2, 1), (1, -1), (-2, 2)],
    // W -> S (I.WS)
    [(1, 0), (-1, 0), (2, 0), (-1, -1), (2, 2)],
];
const RAW_I_CCW_TETRIO: [[(i8, i8); 5]; 4] = [
    // N -> W (I.NW)
    [(0, -1), (-1, -1), (2, -1), (2, -2), (-1, 1)],
    // E -> N (I.EN)
    [(-1, 0), (-2, 0), (1, 0), (-2, -2), (1, 1)],
    // S -> E (I.SE)
    [(0, 1), (-2, 1), (1, 1), (-2, 2), (1, -1)],
    // W -> S (I.WS)
    [(1, 0), (2, 0), (-1, 0), (2, 2), (-1, -1)],
];
const RAW_I_180: [[(i8, i8); 2]; 4] = [
    [(1, -1), (1, 0)],
    [(-1, -1), (0, -1)],
    [(-1, 1), (-1, 0)],
    [(1, 1), (0, 1)],
];
const RAW_O_CW: [[(i8, i8); 1]; 4] = [[(0, 1)], [(1, 0)], [(0, -1)], [(-1, 0)]];
const RAW_O_CCW: [[(i8, i8); 1]; 4] = [[(1, 0)], [(0, -1)], [(-1, 0)], [(0, 1)]];
const RAW_O_180: [[(i8, i8); 1]; 4] = [[(1, 1)], [(1, -1)], [(-1, -1)], [(-1, 1)]];

pub(crate) fn raw_kicks(p: Piece, o: usize, dir: i8, physics: Physics) -> &'static [(i8, i8)] {
    if p == Piece::O {
        return if dir == 2 {
            &RAW_O_180[o]
        } else if dir == 1 {
            &RAW_O_CW[o]
        } else {
            &RAW_O_CCW[o]
        };
    }
    if p == Piece::I {
        if dir == 2 {
            return &RAW_I_180[o];
        }
        if dir == 1 {
            if physics == Physics::Tetrio && o == 0 {
                return &RAW_I_NE_TETRIO;
            }
            return &RAW_I_CW[o];
        }
        return match physics {
            Physics::Jstris => &RAW_I_CCW[o],
            Physics::Tetrio => &RAW_I_CCW_TETRIO[o],
        };
    }
    if dir == 2 {
        return match physics {
            Physics::Jstris => &RAW_J_180_JSTRIS[o],
            Physics::Tetrio => &RAW_J_180_TETRIO[o],
        };
    }
    if dir == 1 {
        &RAW_J_CW[o]
    } else {
        &RAW_J_CCW[o]
    }
}
fn origin_rotate_forward(
    board: u64,
    p: Piece,
    st: ExactState,
    dir: i8,
    height: u8,
    physics: Physics,
) -> Option<ExactState> {
    let no = ((st.o as i8
        + if dir == 2 {
            2
        } else if dir == 1 {
            1
        } else {
            3
        })
        & 3) as u8;
    for &(dx, dy) in raw_kicks(p, st.o as usize, dir, physics) {
        let n = ExactState {
            o: no,
            x: st.x + dx,
            y: st.y + dy,
        };
        if !origin_collides(board, p, no, n.x, n.y, height) {
            return Some(n);
        }
    }
    None
}
fn origin_harddrop_reachable(
    board: u64,
    p: Piece,
    st: ExactState,
    height: u8,
    appear_y: i8,
) -> bool {
    let (_, _, min_y, max_y) = origin_bounds(p, st.o);
    let mut y = st.y + 1;
    // Above `height - 1 - min_y`, every cell of the piece sits above the board
    // and cannot collide (horizontal bounds already hold at `st`).
    let limit = (height as i8 - 1 - min_y).min(appear_y - max_y);
    while y <= limit {
        if origin_collides(board, p, st.o, st.x, y, height) {
            return false;
        }
        y += 1;
    }
    true
}

const EXACT_APPEAR_Y: i8 = 24;
const EXACT_X_MIN: i8 = -4;
const EXACT_X_MAX: i8 = 13;
const EXACT_Y_MIN: i8 = -4;
const EXACT_Y_MAX: i8 = 31;
const EXACT_X_COUNT: usize = (EXACT_X_MAX - EXACT_X_MIN + 1) as usize;
const EXACT_Y_COUNT: usize = (EXACT_Y_MAX - EXACT_Y_MIN + 1) as usize;
const EXACT_STATE_COUNT: usize = 4 * EXACT_X_COUNT * EXACT_Y_COUNT;
const EXACT_SEEN_WORDS: usize = EXACT_STATE_COUNT.div_ceil(64);

#[inline]
fn exact_state_id(st: ExactState) -> Option<usize> {
    if !(EXACT_X_MIN..=EXACT_X_MAX).contains(&st.x) || !(EXACT_Y_MIN..=EXACT_Y_MAX).contains(&st.y)
    {
        return None;
    }
    let x = (st.x - EXACT_X_MIN) as usize;
    let y = (st.y - EXACT_Y_MIN) as usize;
    Some((st.o as usize & 3) * EXACT_X_COUNT * EXACT_Y_COUNT + y * EXACT_X_COUNT + x)
}

#[inline]
fn push_exact_unseen(
    stack: &mut [ExactState; EXACT_STATE_COUNT],
    stack_len: &mut usize,
    seen: &mut [u64; EXACT_SEEN_WORDS],
    st: ExactState,
) {
    let Some(id) = exact_state_id(st) else {
        return;
    };
    let word = id >> 6;
    let bit = 1u64 << (id & 63);
    if seen[word] & bit != 0 {
        return;
    }
    seen[word] |= bit;
    stack[*stack_len] = st;
    *stack_len += 1;
}

fn origin_state_reachable(
    board: u64,
    p: Piece,
    starts: &[ExactState],
    height: u8,
    physics: Physics,
) -> bool {
    if starts.is_empty() {
        return false;
    }
    // Fast path: check direct hard-drop reachability before zero-initializing
    // the ~10 KiB reverse-BFS stack and visited bitset.
    for &st in starts {
        let (_, _, _, max_y) = origin_bounds(p, st.o);
        if st.y + max_y >= EXACT_APPEAR_Y
            || origin_harddrop_reachable(board, p, st, height, EXACT_APPEAR_Y)
        {
            return true;
        }
    }
    let mut stack = [ExactState { o: 0, x: 0, y: 0 }; EXACT_STATE_COUNT];
    let mut stack_len = 0usize;
    let mut seen = [0u64; EXACT_SEEN_WORDS];
    for &st in starts {
        push_exact_unseen(&mut stack, &mut stack_len, &mut seen, st);
    }
    while stack_len != 0 {
        stack_len -= 1;
        let st = stack[stack_len];
        let (_, _, _, max_y) = origin_bounds(p, st.o);
        if st.y + max_y >= EXACT_APPEAR_Y
            || origin_harddrop_reachable(board, p, st, height, EXACT_APPEAR_Y)
        {
            return true;
        }
        let up = ExactState {
            o: st.o,
            x: st.x,
            y: st.y + 1,
        };
        if !origin_collides(board, p, up.o, up.x, up.y, height) {
            push_exact_unseen(&mut stack, &mut stack_len, &mut seen, up);
        }
        for nx in [st.x - 1, st.x + 1] {
            let n = ExactState {
                o: st.o,
                x: nx,
                y: st.y,
            };
            if !origin_collides(board, p, n.o, n.x, n.y, height) {
                push_exact_unseen(&mut stack, &mut stack_len, &mut seen, n);
            }
        }
        for dir in [1i8, -1, 2] {
            let po = ((st.o as i8
                - if dir == 2 {
                    2
                } else if dir == 1 {
                    1
                } else {
                    3
                })
                & 3) as u8;
            for &(dx, dy) in raw_kicks(p, po as usize, dir, physics) {
                let prev = ExactState {
                    o: po,
                    x: st.x - dx,
                    y: st.y - dy,
                };
                if origin_collides(board, p, po, prev.x, prev.y, height) {
                    continue;
                }
                if origin_rotate_forward(board, p, prev, dir, height, physics) == Some(st) {
                    push_exact_unseen(&mut stack, &mut stack_len, &mut seen, prev);
                }
            }
        }
    }
    false
}

#[inline]
fn corner_block(board: u64, x: i8, y: i8, height: u8) -> bool {
    if !(0..10).contains(&x) || y < 0 {
        return true;
    }
    if y >= height as i8 {
        return false;
    }
    board & (1u64 << (y as u32 * 10 + x as u32)) != 0
}
#[inline]
fn t_front_filled(board: u64, st: ExactState, height: u8) -> bool {
    match st.o & 3 {
        0 => {
            corner_block(board, st.x - 1, st.y + 1, height)
                && corner_block(board, st.x + 1, st.y + 1, height)
        }
        2 => {
            corner_block(board, st.x - 1, st.y - 1, height)
                && corner_block(board, st.x + 1, st.y - 1, height)
        }
        3 => {
            corner_block(board, st.x - 1, st.y - 1, height)
                && corner_block(board, st.x - 1, st.y + 1, height)
        }
        _ => {
            corner_block(board, st.x + 1, st.y - 1, height)
                && corner_block(board, st.x + 1, st.y + 1, height)
        }
    }
}
// O(1) extraction of exact SRS-origin placements matching a 4-cell target mask
// from its bounding box bottom-left corner (at most 1 anchor per orientation).
#[inline]
fn matching_origin_states(
    board: u64,
    p: Piece,
    target_cells: u64,
    height: u8,
) -> ([ExactState; 4], usize) {
    let mut out = [ExactState { o: 0, x: 0, y: 0 }; 4];
    if target_cells == 0 || (target_cells & board) != 0 {
        return (out, 0);
    }
    let min_y = (target_cells.trailing_zeros() / 10) as i8;
    let shifted = target_cells >> (min_y as u32 * 10);
    if (shifted >> 40) != 0 {
        return (out, 0);
    }
    let cols = (shifted | (shifted >> 10) | (shifted >> 20) | (shifted >> 30)) & 0x3ff;
    let min_x = cols.trailing_zeros() as i8;
    let mut len = 0usize;
    for o in 0..4u8 {
        let (min_ox, max_ox, min_oy, max_oy) = origin_bounds(p, o);
        let x = min_x - min_ox;
        let y = min_y - min_oy;
        if x + max_ox >= 10 || y + max_oy >= height as i8 {
            continue;
        }
        if origin_mask(p, o, x, y, height) == Some(target_cells) {
            out[len] = ExactState { o, x, y };
            len += 1;
        }
    }
    (out, len)
}

/// 0 = not a T-spin, 1 = Mini, 2 = Regular.  This mirrors the spin checks used
/// by SFinder cover for the default starting-B2B=0 wrapper contract.
pub fn tspin_kind_exact(board: u64, target_cells: u64, height: u8, physics: Physics) -> u8 {
    let p = Piece::T;
    let (targets, target_len) = matching_origin_states(board, p, target_cells, height);
    let mut best = 0u8;
    for &st in &targets[..target_len] {
        let corners = [
            corner_block(board, st.x - 1, st.y - 1, height),
            corner_block(board, st.x - 1, st.y + 1, height),
            corner_block(board, st.x + 1, st.y - 1, height),
            corner_block(board, st.x + 1, st.y + 1, height),
        ];
        if corners.into_iter().filter(|&x| x).count() < 3 {
            continue;
        }
        let front = t_front_filled(board, st, height);
        for dir in [1i8, -1, 2] {
            let po = ((st.o as i8
                - if dir == 2 {
                    2
                } else if dir == 1 {
                    1
                } else {
                    3
                })
                & 3) as u8;
            for (idx, &(dx, dy)) in raw_kicks(p, po as usize, dir, physics).iter().enumerate() {
                let prev = ExactState {
                    o: po,
                    x: st.x - dx,
                    y: st.y - dy,
                };
                // SFinder bounds the pre-rotation mino by the spawn height, not the lock domain.
                let (_, _, _, max_y) = origin_bounds(p, po);
                if prev.y + max_y >= EXACT_APPEAR_Y
                    || origin_collides(board, p, po, prev.x, prev.y, height)
                {
                    continue;
                }
                if origin_rotate_forward(board, p, prev, dir, height, physics) != Some(st) {
                    continue;
                }
                if !origin_state_reachable(board, p, &[prev], height, physics) {
                    continue;
                }
                let privilege = dir != 2 && idx == 4 && (po & 1) == 0;
                let kind = if front || privilege { 2 } else { 1 };
                best = best.max(kind);
                if best == 2 {
                    return 2;
                }
            }
        }
    }
    best
}

/// SFinder-cover style reverse locked reachability for one exact operation.
pub fn reachable_exact_locked(
    board: u64,
    p: Piece,
    target_cells: u64,
    height: u8,
    physics: Physics,
) -> bool {
    let (starts, start_len) = matching_origin_states(board, p, target_cells, height);
    origin_state_reachable(board, p, &starts[..start_len], height, physics)
}

#[inline]
fn apply_kick_list_u64(
    mut remaining: u64,
    valid_no: u64,
    reach_no: u64,
    kicks: &[(i8, i8)],
    out_no: &mut u64,
) {
    for &(dx, dy) in kicks {
        let delta = dx as i32 + dy as i32 * 10;
        let valid_shifted = if delta >= 0 {
            valid_no >> (delta as u32)
        } else {
            valid_no << ((-delta) as u32)
        };
        let src_ok = remaining & SRC_X_MASK_6ROWS[(dx + 3) as usize] & valid_shifted;
        if src_ok != 0 {
            let dst = if delta >= 0 {
                src_ok << (delta as u32)
            } else {
                src_ok >> ((-delta) as u32)
            };
            *out_no |= dst & !reach_no;
            remaining &= !src_ok;
            if remaining == 0 {
                break;
            }
        }
    }
}

#[inline]
fn emit_locks_u64_filtered(
    board: u64,
    p: Piece,
    o: usize,
    height: u8,
    mut locks: u64,
    out: &mut Vec<Placement>,
    keep: &mut impl FnMut(u64) -> bool,
) {
    let origin_mask = CELL_MASK_ORIGIN[p as usize][o];
    while locks != 0 {
        let bit = locks.trailing_zeros();
        locks &= locks - 1;
        let bits = origin_mask << bit;
        let raw = board | bits;
        let next = normalize_after_placement(raw, height);
        if !keep(next) {
            continue;
        }
        let (x, y) = XY_LUT_40[bit as usize];
        out.push(Placement {
            piece: p,
            orientation: o as u8,
            x,
            y,
            board: next,
            raw_board: raw,
            cells: bits,
        });
    }
}

// Native 64-bit stride-10 reachability for 2..=4-line boards (<= 60 bits) with
// vertical hard-drop pre-seeding. When all valid anchors are drop-reachable
// (no overhangs for this piece), the BFS and rotation loops are skipped entirely.
pub(crate) fn reachable_placements_small_into(
    board: u64,
    p: Piece,
    height: u8,
    physics: Physics,
    out: &mut Vec<Placement>,
    mut keep: impl FnMut(u64) -> bool,
) {
    let hi = (height - 2) as usize;
    let pi = p as usize;
    let occupied = board & board_mask(height);
    let bounds = &BOUNDS10[hi][pi];
    let inside = &INSIDE10[hi][pi];
    let offs = &CELL_OFFSETS_10[pi];
    let spawn_rows = 0xfffffu64 << (height as u32 * 10);

    if p == Piece::O {
        let o0 = offs[0];
        let blocked = (occupied >> o0[0])
            | (occupied >> o0[1])
            | (occupied >> o0[2])
            | (occupied >> o0[3]);
        let valid0 = bounds[0] & !blocked;
        if (valid0 & inside[0]) == 0 {
            return;
        }
        // Flood straight down from spawn_rows (at most height = 4 rows).
        let mut reach = valid0 & spawn_rows;
        reach |= (reach >> 10) & valid0;
        reach |= (reach >> 10) & valid0;
        reach |= (reach >> 10) & valid0;
        reach |= (reach >> 10) & valid0;
        if (valid0 & !reach) != 0 {
            let mut frontier = (((reach & NOT_COL9_6ROWS) << 1)
                | ((reach & NOT_COL0_6ROWS) >> 1))
                & valid0
                & !reach;
            while frontier != 0 {
                reach |= frontier;
                // Drop newly reached overhang cells straight down too.
                let mut drop = (frontier >> 10) & valid0 & !reach;
                while drop != 0 {
                    reach |= drop;
                    frontier |= drop;
                    drop = (drop >> 10) & valid0 & !reach;
                }
                frontier = (((frontier & NOT_COL9_6ROWS) << 1)
                    | ((frontier & NOT_COL0_6ROWS) >> 1))
                    & valid0
                    & !reach;
            }
        }
        let locks = reach & inside[0] & !(valid0 << 10);
        emit_locks_u64_filtered(board, p, 0, height, locks, out, &mut keep);
        return;
    }

    let mut valid = [0u64; 4];
    let unique_orientations = match p {
        Piece::I | Piece::S | Piece::Z => 2usize,
        _ => 4usize,
    };
    for o in 0..unique_orientations {
        let oo = offs[o];
        let blocked = (occupied >> oo[0])
            | (occupied >> oo[1])
            | (occupied >> oo[2])
            | (occupied >> oo[3]);
        valid[o] = bounds[o] & !blocked;
    }
    if unique_orientations == 2 {
        valid[2] = valid[0];
        valid[3] = valid[1];
        if (valid[0] & inside[0]) | (valid[1] & inside[1]) == 0 {
            return;
        }
    } else if (valid[0] & inside[0])
        | (valid[1] & inside[1])
        | (valid[2] & inside[2])
        | (valid[3] & inside[3])
        == 0
    {
        return;
    }

    let mut reach = [0u64; 4];
    for o in 0..unique_orientations {
        let v = valid[o];
        let mut r = v & spawn_rows;
        r |= (r >> 10) & v;
        r |= (r >> 10) & v;
        r |= (r >> 10) & v;
        r |= (r >> 10) & v;
        reach[o] = r;
    }
    if unique_orientations == 2 {
        reach[2] = reach[0];
        reach[3] = reach[1];
    }

    let unreached = (valid[0] & !reach[0])
        | (valid[1] & !reach[1])
        | (valid[2] & !reach[2])
        | (valid[3] & !reach[3]);

    if unreached != 0 {
        let (cw_kicks, ccw_kicks) = if p == Piece::I {
            match physics {
                Physics::Jstris => (&I_CW, &I_CCW),
                Physics::Tetrio => (&TETRIO_I_CW, &TETRIO_I_CCW),
            }
        } else {
            (&JLSTZ_CW, &JLSTZ_CCW)
        };
        let use_tetrio_half = physics == Physics::Tetrio && p != Piece::I;
        let mut frontier = reach;

        while (frontier[0] | frontier[1] | frontier[2] | frontier[3]) != 0 {
            let mut next = [0u64; 4];
            for o in 0..4usize {
                let f = frontier[o];
                if f != 0 {
                    next[o] |= (((f & NOT_COL9_6ROWS) << 1)
                        | ((f & NOT_COL0_6ROWS) >> 1)
                        | (f >> 10))
                        & valid[o]
                        & !reach[o];
                }
            }
            for o in 0..4usize {
                let f = frontier[o];
                if f == 0 {
                    continue;
                }
                let cw_no = (o + 1) & 3;
                apply_kick_list_u64(
                    f,
                    valid[cw_no],
                    reach[cw_no],
                    &cw_kicks[o],
                    &mut next[cw_no],
                );
                let ccw_no = (o + 3) & 3;
                apply_kick_list_u64(
                    f,
                    valid[ccw_no],
                    reach[ccw_no],
                    &ccw_kicks[o],
                    &mut next[ccw_no],
                );
                let half_no = (o + 2) & 3;
                let half: &[(i8, i8)] = if use_tetrio_half {
                    &TETRIO_HALF[o]
                } else {
                    &HALF[o]
                };
                apply_kick_list_u64(f, valid[half_no], reach[half_no], half, &mut next[half_no]);
            }
            let mut still_unreached = 0u64;
            for o in 0..4usize {
                let mut n = next[o];
                if n != 0 {
                    reach[o] |= n;
                    let v = valid[o];
                    let mut drop = (n >> 10) & v & !reach[o];
                    while drop != 0 {
                        reach[o] |= drop;
                        n |= drop;
                        drop = (drop >> 10) & v & !reach[o];
                    }
                    next[o] = n;
                }
                still_unreached |= valid[o] & !reach[o];
            }
            if still_unreached == 0 {
                break;
            }
            frontier = next;
        }
    }

    let l0 = reach[0] & inside[0] & !(valid[0] << 10);
    let l1 = reach[1] & inside[1] & !(valid[1] << 10);
    let mut l2 = reach[2] & inside[2] & !(valid[2] << 10);
    let mut l3 = reach[3] & inside[3] & !(valid[3] << 10);
    if unique_orientations == 2 {
        l2 &= !l0;
        l3 &= !l1;
    }
    emit_locks_u64_filtered(board, p, 0, height, l0, out, &mut keep);
    emit_locks_u64_filtered(board, p, 1, height, l1, out, &mut keep);
    emit_locks_u64_filtered(board, p, 2, height, l2, out, &mut keep);
    emit_locks_u64_filtered(board, p, 3, height, l3, out, &mut keep);
}

#[inline]
fn apply_kick_list_u128(
    mut remaining: u128,
    valid_no: u128,
    reach_no: u128,
    kicks: &[(i8, i8)],
    out_no: &mut u128,
) {
    for &(dx, dy) in kicks {
        let delta = dx as i32 + dy as i32 * 10;
        let valid_shifted = if delta >= 0 {
            valid_no >> (delta as u32)
        } else {
            valid_no << ((-delta) as u32)
        };
        let src_ok = remaining & SRC_X_MASK_8ROWS[(dx + 3) as usize] & valid_shifted;
        if src_ok != 0 {
            let dst = if delta >= 0 {
                src_ok << (delta as u32)
            } else {
                src_ok >> ((-delta) as u32)
            };
            *out_no |= dst & !reach_no;
            remaining &= !src_ok;
            if remaining == 0 {
                break;
            }
        }
    }
}

#[inline]
fn emit_locks_u64_filtered_large(
    board: u64,
    p: Piece,
    o: usize,
    height: u8,
    mut locks: u64,
    out: &mut Vec<Placement>,
    keep: &mut impl FnMut(u64) -> bool,
) {
    let origin_mask = CELL_MASK_ORIGIN[p as usize][o];
    while locks != 0 {
        let bit = locks.trailing_zeros();
        locks &= locks - 1;
        let bits = origin_mask << bit;
        let raw = board | bits;
        let next = normalize_after_placement(raw, height);
        if !keep(next) {
            continue;
        }
        let (x, y) = XY_LUT_60[bit as usize];
        out.push(Placement {
            piece: p,
            orientation: o as u8,
            x,
            y,
            board: next,
            raw_board: raw,
            cells: bits,
        });
    }
}

// Native stride-10 128-bit reachability for 5..=6-line boards (<= 80 bits),
// eliminating board_to_anchor_space, dynamic anchor_bounds, and lock seen[].
pub(crate) fn reachable_placements_large_into(
    board: u64,
    p: Piece,
    height: u8,
    physics: Physics,
    out: &mut Vec<Placement>,
    mut keep: impl FnMut(u64) -> bool,
) {
    let hi = (height - 5) as usize;
    let pi = p as usize;
    let occupied = (board & board_mask(height)) as u128;
    let bounds = &BOUNDS10_LARGE[hi][pi];
    let inside = &INSIDE10_LARGE[hi][pi];
    let offs = &CELL_OFFSETS_10[pi];
    let spawn_rows = 0xfffffu128 << (height as u32 * 10);

    if p == Piece::O {
        let o0 = offs[0];
        let blocked = (occupied >> o0[0])
            | (occupied >> o0[1])
            | (occupied >> o0[2])
            | (occupied >> o0[3]);
        let valid0 = bounds[0] & !blocked;
        if (valid0 & inside[0]) == 0 {
            return;
        }
        let mut reach = valid0 & spawn_rows;
        reach |= (reach >> 10) & valid0;
        reach |= (reach >> 10) & valid0;
        reach |= (reach >> 10) & valid0;
        reach |= (reach >> 10) & valid0;
        reach |= (reach >> 10) & valid0;
        if height == 6 {
            reach |= (reach >> 10) & valid0;
        }
        if (valid0 & !reach) != 0 {
            let mut frontier = (((reach & NOT_COL9_8ROWS) << 1)
                | ((reach & NOT_COL0_8ROWS) >> 1))
                & valid0
                & !reach;
            while frontier != 0 {
                reach |= frontier;
                let mut drop = (frontier >> 10) & valid0 & !reach;
                while drop != 0 {
                    reach |= drop;
                    frontier |= drop;
                    drop = (drop >> 10) & valid0 & !reach;
                }
                frontier = (((frontier & NOT_COL9_8ROWS) << 1)
                    | ((frontier & NOT_COL0_8ROWS) >> 1))
                    & valid0
                    & !reach;
            }
        }
        let locks = (reach & inside[0] & !(valid0 << 10)) as u64;
        emit_locks_u64_filtered_large(board, p, 0, height, locks, out, &mut keep);
        return;
    }

    let mut valid = [0u128; 4];
    let unique_orientations = match p {
        Piece::I | Piece::S | Piece::Z => 2usize,
        _ => 4usize,
    };
    for o in 0..unique_orientations {
        let oo = offs[o];
        let blocked = (occupied >> oo[0])
            | (occupied >> oo[1])
            | (occupied >> oo[2])
            | (occupied >> oo[3]);
        valid[o] = bounds[o] & !blocked;
    }
    if unique_orientations == 2 {
        valid[2] = valid[0];
        valid[3] = valid[1];
        if (valid[0] & inside[0]) | (valid[1] & inside[1]) == 0 {
            return;
        }
    } else if (valid[0] & inside[0])
        | (valid[1] & inside[1])
        | (valid[2] & inside[2])
        | (valid[3] & inside[3])
        == 0
    {
        return;
    }

    let mut reach = [0u128; 4];
    for o in 0..unique_orientations {
        let v = valid[o];
        let mut r = v & spawn_rows;
        r |= (r >> 10) & v;
        r |= (r >> 10) & v;
        r |= (r >> 10) & v;
        r |= (r >> 10) & v;
        r |= (r >> 10) & v;
        if height == 6 {
            r |= (r >> 10) & v;
        }
        reach[o] = r;
    }
    if unique_orientations == 2 {
        reach[2] = reach[0];
        reach[3] = reach[1];
    }

    let unreached = (valid[0] & !reach[0])
        | (valid[1] & !reach[1])
        | (valid[2] & !reach[2])
        | (valid[3] & !reach[3]);

    if unreached != 0 {
        let (cw_kicks, ccw_kicks) = if p == Piece::I {
            match physics {
                Physics::Jstris => (&I_CW, &I_CCW),
                Physics::Tetrio => (&TETRIO_I_CW, &TETRIO_I_CCW),
            }
        } else {
            (&JLSTZ_CW, &JLSTZ_CCW)
        };
        let use_tetrio_half = physics == Physics::Tetrio && p != Piece::I;
        let mut frontier = reach;

        while (frontier[0] | frontier[1] | frontier[2] | frontier[3]) != 0 {
            let mut next = [0u128; 4];
            for o in 0..4usize {
                let f = frontier[o];
                if f != 0 {
                    next[o] |= (((f & NOT_COL9_8ROWS) << 1)
                        | ((f & NOT_COL0_8ROWS) >> 1)
                        | (f >> 10))
                        & valid[o]
                        & !reach[o];
                }
            }
            for o in 0..4usize {
                let f = frontier[o];
                if f == 0 {
                    continue;
                }
                let cw_no = (o + 1) & 3;
                apply_kick_list_u128(
                    f,
                    valid[cw_no],
                    reach[cw_no],
                    &cw_kicks[o],
                    &mut next[cw_no],
                );
                let ccw_no = (o + 3) & 3;
                apply_kick_list_u128(
                    f,
                    valid[ccw_no],
                    reach[ccw_no],
                    &ccw_kicks[o],
                    &mut next[ccw_no],
                );
                let half_no = (o + 2) & 3;
                let half: &[(i8, i8)] = if use_tetrio_half {
                    &TETRIO_HALF[o]
                } else {
                    &HALF[o]
                };
                apply_kick_list_u128(f, valid[half_no], reach[half_no], half, &mut next[half_no]);
            }
            let mut still_unreached = 0u128;
            for o in 0..4usize {
                let mut n = next[o];
                if n != 0 {
                    reach[o] |= n;
                    let v = valid[o];
                    let mut drop = (n >> 10) & v & !reach[o];
                    while drop != 0 {
                        reach[o] |= drop;
                        n |= drop;
                        drop = (drop >> 10) & v & !reach[o];
                    }
                    next[o] = n;
                }
                still_unreached |= valid[o] & !reach[o];
            }
            if still_unreached == 0 {
                break;
            }
            frontier = next;
        }
    }

    let l0 = (reach[0] & inside[0] & !(valid[0] << 10)) as u64;
    let l1 = (reach[1] & inside[1] & !(valid[1] << 10)) as u64;
    let mut l2 = (reach[2] & inside[2] & !(valid[2] << 10)) as u64;
    let mut l3 = (reach[3] & inside[3] & !(valid[3] << 10)) as u64;
    if unique_orientations == 2 {
        l2 &= !l0;
        l3 &= !l1;
    }
    emit_locks_u64_filtered_large(board, p, 0, height, l0, out, &mut keep);
    emit_locks_u64_filtered_large(board, p, 1, height, l1, out, &mut keep);
    emit_locks_u64_filtered_large(board, p, 2, height, l2, out, &mut keep);
    emit_locks_u64_filtered_large(board, p, 3, height, l3, out, &mut keep);
}

pub(crate) fn reachable_placements_into_filtered(
    board: u64,
    p: Piece,
    height: u8,
    physics: Physics,
    out: &mut Vec<Placement>,
    mut keep: impl FnMut(u64) -> bool,
) {
    out.clear();
    if (2..=4).contains(&height) {
        reachable_placements_small_into(board, p, height, physics, out, keep);
        return;
    }
    if (5..=6).contains(&height) {
        reachable_placements_large_into(board, p, height, physics, out, keep);
        return;
    }
    let (valid, inside) = valid_anchor_masks(board, p, height);
    if (0..4).all(|o| valid[o] & inside[o] == 0) {
        return;
    }
    let spawn_rows =
        (0xffffu128 << (height as u32 * 16)) | (0xffffu128 << ((height as u32 + 1) * 16));
    if p == Piece::O {
        let v = valid[0];
        let mut reach0 = v & spawn_rows;
        for _ in 0..height {
            reach0 |= (reach0 >> 16) & v;
        }
        if (v & !reach0) != 0 {
            let mut frontier0 = ((reach0 << 1) | (reach0 >> 1)) & v & !reach0;
            while frontier0 != 0 {
                reach0 |= frontier0;
                let mut drop = (frontier0 >> 16) & v & !reach0;
                while drop != 0 {
                    reach0 |= drop;
                    frontier0 |= drop;
                    drop = (drop >> 16) & v & !reach0;
                }
                frontier0 = ((frontier0 << 1) | (frontier0 >> 1)) & v & !reach0;
            }
        }
        let mut locks = reach0 & inside[0] & !(v << 16);
        while locks != 0 {
            let bit = locks.trailing_zeros();
            locks &= locks - 1;
            let y = (bit / 16) as i8;
            let x = (bit % 16) as i8;
            let bits = place_bits(p, 0, x, y);
            let raw = board | bits;
            let next = normalize_after_placement(raw, height);
            if !keep(next) {
                continue;
            }
            out.push(Placement {
                piece: p,
                orientation: 0,
                x,
                y,
                board: next,
                raw_board: raw,
                cells: bits,
            });
        }
        return;
    }
    let mut reach = [0u128; 4];
    for o in 0..4 {
        let v = valid[o];
        let mut r = v & spawn_rows;
        for _ in 0..height {
            r |= (r >> 16) & v;
        }
        reach[o] = r;
    }
    if (0..4).any(|o| (valid[o] & !reach[o]) != 0) {
        let mut frontier = reach;
        while frontier.iter().any(|&x| x != 0) {
            let mut next = [0u128; 4];
            for o in 0..4 {
                next[o] |= ((frontier[o] << 1) | (frontier[o] >> 1) | (frontier[o] >> 16))
                    & valid[o]
                    & !reach[o];
            }
            let rotated = add_rotation_frontier(p, &frontier, &reach, &valid, physics);
            let mut still_unreached = false;
            for o in 0..4 {
                next[o] |= rotated[o] & !reach[o];
                let mut n = next[o];
                if n != 0 {
                    reach[o] |= n;
                    let v = valid[o];
                    let mut drop = (n >> 16) & v & !reach[o];
                    while drop != 0 {
                        reach[o] |= drop;
                        n |= drop;
                        drop = (drop >> 16) & v & !reach[o];
                    }
                    next[o] = n;
                }
                still_unreached |= (valid[o] & !reach[o]) != 0;
            }
            if !still_unreached {
                break;
            }
            frontier = next;
        }
    }
    let mask = board_mask(height);
    let mut seen = [0u64; 4];
    for o in 0..4usize {
        let downable = valid[o] << 16;
        let mut locks = reach[o] & inside[o] & !downable;
        while locks != 0 {
            let bit = locks.trailing_zeros();
            locks &= locks - 1;
            let y = (bit / 16) as i8;
            let x = (bit % 16) as i8;
            let bits = place_bits(p, o as u8, x, y);
            if bits & board != 0 || bits & !mask != 0 {
                continue;
            }
            let co = match p {
                Piece::O => 0,
                Piece::I | Piece::S | Piece::Z => (o as u8) & 1,
                _ => o as u8,
            };
            let index = co as usize * 60 + y as usize * 10 + x as usize;
            debug_assert!(x >= 0 && x < 10 && y >= 0 && y < 6);
            let flag = 1u64 << (index & 63);
            if seen[index >> 6] & flag != 0 {
                continue;
            }
            seen[index >> 6] |= flag;
            let raw = board | bits;
            let next = normalize_after_placement(raw, height);
            if !keep(next) {
                continue;
            }
            out.push(Placement {
                piece: p,
                orientation: o as u8,
                x,
                y,
                board: next,
                raw_board: raw,
                cells: bits,
            });
        }
    }
}

pub fn reachable_placements_with_physics(
    board: u64,
    p: Piece,
    height: u8,
    physics: Physics,
) -> Vec<Placement> {
    let mut out = Vec::with_capacity(48);
    reachable_placements_into_filtered(board, p, height, physics, &mut out, |_| true);
    out
}

// Frozen pre-optimization oracle for exact ordering and geometry comparisons.
#[cfg(test)]
pub(crate) fn reachable_placements_linear_reference(
    board: u64,
    p: Piece,
    height: u8,
    physics: Physics,
) -> Vec<Placement> {
    let (valid, inside) = valid_anchor_masks(board, p, height);
    // reach[o] is always a subset of valid[o], and emitted locks are also
    // restricted by inside[o]. If no orientation has any valid in-board anchor,
    // the frontier can never produce a locked placement.
    if (0..4).all(|o| valid[o] & inside[o] == 0) {
        return Vec::new();
    }
    let mut reach = [0u128; 4];
    let spawn_rows =
        (0xffffu128 << (height as u32 * 16)) | (0xffffu128 << ((height as u32 + 1) * 16));
    for o in 0..4 {
        reach[o] = valid[o] & spawn_rows
    }
    let mut frontier = reach;
    while frontier.iter().any(|&x| x != 0) {
        let mut next = [0u128; 4];
        for o in 0..4 {
            next[o] |= ((frontier[o] << 1) | (frontier[o] >> 1) | (frontier[o] >> 16))
                & valid[o]
                & !reach[o];
        }
        let rotated = add_rotation_frontier(p, &frontier, &reach, &valid, physics);
        for o in 0..4 {
            next[o] |= rotated[o] & !reach[o];
            reach[o] |= next[o];
        }
        frontier = next;
    }
    let mask = board_mask(height);
    let mut out = Vec::with_capacity(48);
    // Lock counts are tiny. A linear scan over the already-emitted compact
    // keys avoids allocating a hash table for every placement query.
    let mut dedup4 = [0u64; 256];
    let mut dedup_tall = [0u128; 256];
    let mut dedup_len = 0usize;
    for o in 0..4usize {
        let downable = valid[o] << 16;
        let mut locks = reach[o] & inside[o] & !downable;
        while locks != 0 {
            let bit = locks.trailing_zeros();
            locks &= locks - 1;
            let y = (bit / 16) as i8;
            let x = (bit % 16) as i8;
            let bits = place_bits(p, o as u8, x, y);
            if bits & board != 0 || bits & !mask != 0 {
                continue;
            }
            let raw = board | bits;
            let next = normalize_after_placement(raw, height);
            let co = match p {
                Piece::O => 0,
                Piece::I | Piece::S | Piece::Z => (o as u8) & 1,
                _ => o as u8,
            };
            let duplicate = if height <= 4 {
                let key = next
                    | ((co as u64) << 40)
                    | ((x as u8 as u64) << 42)
                    | ((y as u8 as u64) << 50);
                if dedup4[..dedup_len].contains(&key) {
                    true
                } else if dedup_len < dedup4.len() {
                    dedup4[dedup_len] = key;
                    false
                } else {
                    false
                }
            } else {
                let key = (next as u128)
                    | ((co as u128) << 64)
                    | ((x as u8 as u128) << 66)
                    | ((y as u8 as u128) << 74);
                if dedup_tall[..dedup_len].contains(&key) {
                    true
                } else if dedup_len < dedup_tall.len() {
                    dedup_tall[dedup_len] = key;
                    false
                } else {
                    false
                }
            };
            if duplicate {
                continue;
            }
            if dedup_len < dedup4.len() {
                dedup_len += 1;
            } else {
                // The fixed array is intentionally much larger than any
                // normal lock set. Preserve correctness if a future ruleset
                // exceeds it by falling back to the output itself.
                if out.iter().any(|pl: &Placement| {
                    pl.board == next
                        && match p {
                            Piece::O => 0,
                            Piece::I | Piece::S | Piece::Z => pl.orientation & 1,
                            _ => pl.orientation,
                        } == co
                        && pl.x == x
                        && pl.y == y
                }) {
                    continue;
                }
            }
            out.push(Placement {
                piece: p,
                orientation: o as u8,
                x,
                y,
                board: next,
                raw_board: raw,
                cells: bits,
            });
        }
    }
    out
}

pub fn reachable_placements(board: u64, p: Piece, height: u8) -> Vec<Placement> {
    reachable_placements_with_physics(board, p, height, Physics::Jstris)
}

#[cfg(test)]
pub(crate) fn reachable_placements_bfs(board: u64, p: Piece, height: u8) -> Vec<Placement> {
    use std::collections::VecDeque;
    #[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
    struct State {
        o: u8,
        x: i8,
        y: i8,
    }
    fn rotate(board: u64, p: Piece, s: State, dir: i8, height: u8) -> Option<State> {
        if p == Piece::O {
            return None;
        }
        let no = ((s.o as i8
            + if dir == 2 {
                2
            } else if dir == 1 {
                1
            } else {
                3
            })
            & 3) as u8;
        if dir == 2 {
            for &(dx, dy) in &HALF[s.o as usize] {
                let n = State {
                    o: no,
                    x: s.x + dx,
                    y: s.y + dy,
                };
                if !collides(board, p, no, n.x, n.y, height) {
                    return Some(n);
                }
            }
        } else {
            let kicks = &if p == Piece::I {
                if dir == 1 { I_CW } else { I_CCW }
            } else if dir == 1 {
                JLSTZ_CW
            } else {
                JLSTZ_CCW
            };
            for &(dx, dy) in &kicks[s.o as usize] {
                let n = State {
                    o: no,
                    x: s.x + dx,
                    y: s.y + dy,
                };
                if !collides(board, p, no, n.x, n.y, height) {
                    return Some(n);
                }
            }
        }
        None
    }
    let mut q = VecDeque::new();
    let mut seen = HashSet::new();
    for o in 0..4u8 {
        for y in height as i8..=height as i8 + 1 {
            for x in 0..=MAX_X[p as usize][o as usize] {
                let s = State { o, x, y };
                if !collides(board, p, o, x, y, height) && seen.insert(s) {
                    q.push_back(s)
                }
            }
        }
    }
    let mask = board_mask(height);
    let mut out = Vec::new();
    let mut dedup = HashSet::new();
    while let Some(s) = q.pop_front() {
        if s.y + MAX_Y[p as usize][s.o as usize] < height as i8
            && collides(board, p, s.o, s.x, s.y - 1, height)
        {
            let bits = place_bits(p, s.o, s.x, s.y);
            if bits & board == 0 && bits & !mask == 0 {
                let raw = board | bits;
                let next = normalize_after_placement(raw, height);
                let co = match p {
                    Piece::O => 0,
                    Piece::I | Piece::S | Piece::Z => s.o & 1,
                    _ => s.o,
                };
                if dedup.insert((next, co, s.x, s.y)) {
                    out.push(Placement {
                        piece: p,
                        orientation: s.o,
                        x: s.x,
                        y: s.y,
                        board: next,
                        raw_board: raw,
                        cells: bits,
                    })
                }
            }
        }
        for n in [
            State {
                o: s.o,
                x: s.x - 1,
                y: s.y,
            },
            State {
                o: s.o,
                x: s.x + 1,
                y: s.y,
            },
            State {
                o: s.o,
                x: s.x,
                y: s.y - 1,
            },
        ] {
            if !collides(board, p, n.o, n.x, n.y, height) && seen.insert(n) {
                q.push_back(n)
            }
        }
        for d in [1, -1, 2] {
            if let Some(n) = rotate(board, p, s, d, height)
                && seen.insert(n)
            {
                q.push_back(n)
            }
        }
    }
    out
}
