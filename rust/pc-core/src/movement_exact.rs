use crate::{Physics, Piece};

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

