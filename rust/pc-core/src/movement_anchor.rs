#[cfg(test)]
use std::collections::HashSet;

use crate::board::MAX_HEIGHT;
#[cfg(test)]
use crate::board::{FULL_ROW, board_mask, normalize_after_placement};

// `seen: [u64; 4]` indexes `co * 60 + y * 10 + x` across 4 canonical orientations.
const _: () = assert!(MAX_HEIGHT == 6 && 4 * 60 <= 4 * 64);
use crate::{Physics, Piece};

#[cfg(test)]
use super::collides;
use super::stride10::{reachable_placements_large_into, reachable_placements_small_into};
use super::Placement;
#[cfg(test)]
use super::{
    ANCHOR_STRIDE, CELLS, HALF, I_CCW, I_CW, JLSTZ_CCW, JLSTZ_CW, MAX_X, MAX_Y,
    TETRIO_HALF, TETRIO_I_CCW, TETRIO_I_CW, place_bits,
};

#[cfg(test)]
#[inline]
fn shift_anchor(bits: u128, delta: i32) -> u128 {
    if delta >= 0 {
        bits.checked_shl(delta as u32).unwrap_or(0)
    } else {
        bits.checked_shr((-delta) as u32).unwrap_or(0)
    }
}

#[cfg(test)]
#[inline]
fn board_to_anchor_space(board: u64, height: u8) -> u128 {
    let mut out = 0u128;
    for y in 0..height {
        out |= (((board >> (y as u32 * 10)) & FULL_ROW) as u128) << (y as u32 * 16);
    }
    out
}
#[cfg(test)]
#[inline]
fn anchor_bounds(max_x: i8, max_y: i8) -> u128 {
    let row = (1u128 << (max_x as u32 + 1)) - 1;
    let mut out = 0u128;
    for y in 0..=max_y {
        out |= row << (y as u32 * 16);
    }
    out
}
#[cfg(test)]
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
#[cfg(test)]
fn add_rotation_frontier(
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


pub(crate) fn reachable_placements_into_filtered(
    board: u64,
    p: Piece,
    height: u8,
    physics: Physics,
    out: &mut Vec<Placement>,
    keep: impl FnMut(u64) -> bool,
) {
    out.clear();
    match height {
        2..=4 => reachable_placements_small_into(board, p, height, physics, out, keep),
        5..=6 => reachable_placements_large_into(board, p, height, physics, out, keep),
        _ => panic!("unsupported board height: {height}"),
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
