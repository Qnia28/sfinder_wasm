use crate::board::{board_mask, normalize_after_placement};
use crate::{Physics, Piece};

use super::{
    CELL_MASK_ORIGIN, CELL_OFFSETS_10, HALF, I_CCW, I_CW, JLSTZ_CCW, JLSTZ_CW, MAX_X, MAX_Y,
    Placement, TETRIO_HALF, TETRIO_I_CCW, TETRIO_I_CW,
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
const fn assert_kick_bounds<const N: usize>(table: &[[(i8, i8); N]; 4]) {
    let mut o = 0usize;
    while o < 4 {
        let mut i = 0usize;
        while i < N {
            let (dx, dy) = table[o][i];
            assert!(dx >= -3 && dx <= 3);
            assert!(dy >= -3 && dy <= 3);
            let delta = dx as i32 + 10 * dy as i32;
            assert!(delta > -64 && delta < 64);
            i += 1;
        }
        o += 1;
    }
}

const _: () = {
    assert_kick_bounds(&JLSTZ_CW);
    assert_kick_bounds(&JLSTZ_CCW);
    assert_kick_bounds(&I_CW);
    assert_kick_bounds(&I_CCW);
    assert_kick_bounds(&HALF);
    assert_kick_bounds(&TETRIO_HALF);
    assert_kick_bounds(&TETRIO_I_CW);
    assert_kick_bounds(&TETRIO_I_CCW);
};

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

