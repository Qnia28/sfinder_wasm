pub const WIDTH: u8 = 10;
pub const MAX_HEIGHT: u8 = 6;
pub const FULL_ROW: u64 = 0x3ff;

const fn left_cols_mask_h4(split: u32) -> u64 {
    let row_mask = (1u64 << (split + 1)) - 1;
    row_mask | (row_mask << 10) | (row_mask << 20) | (row_mask << 30)
}

const LEFT_MASKS_H4: [u64; 8] = [
    0,
    left_cols_mask_h4(1),
    left_cols_mask_h4(2),
    left_cols_mask_h4(3),
    left_cols_mask_h4(4),
    left_cols_mask_h4(5),
    left_cols_mask_h4(6),
    left_cols_mask_h4(7),
];

const fn left_cols_mask_h6(col: u32) -> u64 {
    let row_mask = (1u64 << (col + 1)) - 1;
    row_mask
        | (row_mask << 10)
        | (row_mask << 20)
        | (row_mask << 30)
        | (row_mask << 40)
        | (row_mask << 50)
}

const LEFT_MASKS_H6: [u64; 10] = [
    left_cols_mask_h6(0),
    left_cols_mask_h6(1),
    left_cols_mask_h6(2),
    left_cols_mask_h6(3),
    left_cols_mask_h6(4),
    left_cols_mask_h6(5),
    left_cols_mask_h6(6),
    left_cols_mask_h6(7),
    left_cols_mask_h6(8),
    left_cols_mask_h6(9),
];

const ROW_NO_COL9: u64 = 0x1ff
    | (0x1ff << 10)
    | (0x1ff << 20)
    | (0x1ff << 30)
    | (0x1ff << 40)
    | (0x1ff << 50);

#[inline]
pub fn board_mask(height: u8) -> u64 {
    (1u64 << (height as u32 * 10)) - 1
}

#[inline]
pub fn full_board(height: u8) -> u64 {
    board_mask(height)
}

#[inline]
pub fn row(board: u64, y: u8) -> u64 {
    (board >> (y as u32 * 10)) & FULL_ROW
}

#[inline]
pub fn cleared_floor(board: u64, height: u8) -> u8 {
    let mut c = 0;
    while c < height && row(board, c) == FULL_ROW {
        c += 1
    }
    c
}

#[inline]
pub fn normalize_after_placement(board: u64, height: u8) -> u64 {
    if height == 4 {
        let b = board & ((1u64 << 40) - 1);
        let r0 = b & FULL_ROW;
        let r1 = (b >> 10) & FULL_ROW;
        let r2 = (b >> 20) & FULL_ROW;
        let r3 = (b >> 30) & FULL_ROW;
        if r0 != FULL_ROW && r1 != FULL_ROW && r2 != FULL_ROW && r3 != FULL_ROW {
            return b;
        }
        let mut out = 0u64;
        let mut complete = 0u32;
        let mut shift = 0u32;
        for r in [r0, r1, r2, r3] {
            if r == FULL_ROW {
                complete += 1;
            } else {
                out |= r << shift;
                shift += 10;
            }
        }
        let floor = (1u64 << (complete * 10)) - 1;
        return floor | (out << (complete * 10));
    }
    if height == 5 {
        let b = board & ((1u64 << 50) - 1);
        let r0 = b & FULL_ROW;
        let r1 = (b >> 10) & FULL_ROW;
        let r2 = (b >> 20) & FULL_ROW;
        let r3 = (b >> 30) & FULL_ROW;
        let r4 = (b >> 40) & FULL_ROW;
        if r0 != FULL_ROW
            && r1 != FULL_ROW
            && r2 != FULL_ROW
            && r3 != FULL_ROW
            && r4 != FULL_ROW
        {
            return b;
        }
        let mut out = 0u64;
        let mut complete = 0u32;
        let mut shift = 0u32;
        for r in [r0, r1, r2, r3, r4] {
            if r == FULL_ROW {
                complete += 1;
            } else {
                out |= r << shift;
                shift += 10;
            }
        }
        let floor = (1u64 << (complete * 10)) - 1;
        return floor | (out << (complete * 10));
    }
    if height == 6 {
        let b = board & ((1u64 << 60) - 1);
        let r0 = b & FULL_ROW;
        let r1 = (b >> 10) & FULL_ROW;
        let r2 = (b >> 20) & FULL_ROW;
        let r3 = (b >> 30) & FULL_ROW;
        let r4 = (b >> 40) & FULL_ROW;
        let r5 = (b >> 50) & FULL_ROW;
        if r0 != FULL_ROW
            && r1 != FULL_ROW
            && r2 != FULL_ROW
            && r3 != FULL_ROW
            && r4 != FULL_ROW
            && r5 != FULL_ROW
        {
            return b;
        }
        let mut out = 0u64;
        let mut complete = 0u32;
        let mut shift = 0u32;
        for r in [r0, r1, r2, r3, r4, r5] {
            if r == FULL_ROW {
                complete += 1;
            } else {
                out |= r << shift;
                shift += 10;
            }
        }
        let floor = (1u64 << (complete * 10)) - 1;
        return floor | (out << (complete * 10));
    }
    let mut incomplete = [0u64; MAX_HEIGHT as usize];
    let mut n = 0usize;
    let mut complete = 0u8;
    let mut already_normalized = true;
    for y in 0..height {
        let r = row(board, y);
        if r == FULL_ROW {
            if n != 0 {
                already_normalized = false;
            }
            complete += 1;
        } else {
            incomplete[n] = r;
            n += 1;
        }
    }
    if already_normalized {
        return board & board_mask(height);
    }
    let mut out = if complete == 0 {
        0u64
    } else {
        (1u64 << (complete as u32 * 10)) - 1
    };
    for (i, &r) in incomplete[..n].iter().enumerate() {
        out |= r << ((i as u32 + complete as u32) * 10);
    }
    out
}

#[inline]
pub fn has_isolated_cell(board: u64) -> bool {
    let r0 = (board & 0x3ff) as u32;
    let r1 = ((board >> 10) & 0x3ff) as u32;
    let r2 = ((board >> 20) & 0x3ff) as u32;
    let r3 = ((board >> 30) & 0x3ff) as u32;
    let non_empty = r0 | r1 | r2 | r3;
    let full = r0 & r1 & r2 & r3;
    let walled = |r: u32| r | (((r << 1) | 1) & ((r >> 1) | 0x200) & 0x3ff);
    let every = walled(r0) & walled(r1) & walled(r2) & walled(r3);
    (non_empty & !full & every) != 0
}

#[inline]
pub fn has_imbalanced_split(board: u64) -> bool {
    let r0 = (board & 0x3ff) as u32;
    let r1 = ((board >> 10) & 0x3ff) as u32;
    let r2 = ((board >> 20) & 0x3ff) as u32;
    let r3 = ((board >> 30) & 0x3ff) as u32;
    let mut blocked = (r0 | (r0 >> 1))
        & (r1 | (r1 >> 1))
        & (r2 | (r2 >> 1))
        & (r3 | (r3 >> 1))
        & 0xfe;
    while blocked != 0 {
        let split = blocked.trailing_zeros() as usize;
        blocked &= blocked - 1;
        if (board & LEFT_MASKS_H4[split]).count_ones() & 3 != 0 {
            return true;
        }
    }
    false
}

// Partition columns 0..9 into maximal horizontal runs: columns x and x+1 share
// a run iff some row has both cells empty. Every disconnected run's empty count
// must be divisible by 4.
#[inline]
pub(crate) fn column_run_reject(board: u64, height: u8) -> bool {
    let empty = !board & board_mask(height);
    let pair = empty & (empty >> 1) & ROW_NO_COL9;
    let c = pair | (pair >> 30);
    let c = c | (c >> 20);
    let connected = ((c | (c >> 10)) & 0x1ff) as u32;
    if connected == 0x1ff {
        return empty.count_ones() & 3 != 0;
    }
    let mut gaps = (!connected) & 0x1ff;
    let mut prev_mask = 0u64;
    while gaps != 0 {
        let gap = gaps.trailing_zeros() as usize;
        gaps &= gaps - 1;
        let cur_mask = LEFT_MASKS_H6[gap];
        if (empty & (cur_mask ^ prev_mask)).count_ones() & 3 != 0 {
            return true;
        }
        prev_mask = cur_mask;
    }
    (empty & !prev_mask).count_ones() & 3 != 0
}
