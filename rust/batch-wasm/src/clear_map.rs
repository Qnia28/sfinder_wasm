use pc_core::FULL_ROW;

use crate::common::BatchOperation;

#[derive(Clone, Copy)]
pub(crate) struct ClearInfo {
    available: [u8; 6],
    len: u8,
    complete: u8,
}

pub(crate) fn clear_info_table(height: u8) -> [ClearInfo; 64] {
    let empty = ClearInfo {
        available: [0; 6],
        len: 0,
        complete: 0,
    };
    let mut out = [empty; 64];
    for mask in 0..64u8 {
        let mut info = empty;
        info.complete = mask.count_ones() as u8;
        for row in 0..height {
            if mask & (1 << row) == 0 {
                info.available[info.len as usize] = row;
                info.len += 1;
            }
        }
        out[mask as usize] = info;
    }
    out
}

pub(crate) fn mapped_masks(operations: &[BatchOperation], height: u8) -> Vec<[u64; 64]> {
    operations
        .iter()
        .map(|op| {
            let mut maps = [0u64; 64];
            for cleared in 0..64u8 {
                maps[cleared as usize] = map_original_mask(op.mask, cleared, height);
            }
            maps
        })
        .collect()
}

#[inline]
pub(crate) fn advance_cleared_fast(
    board: u64,
    current_mask: u64,
    cleared_rows: u8,
    height: u8,
    infos: &[ClearInfo; 64],
) -> u8 {
    let info = infos[cleared_rows as usize];
    let raw = board | current_mask;
    let mut next = cleared_rows;
    for cy in info.complete..height {
        if ((raw >> (cy as u32 * 10)) & FULL_ROW) == FULL_ROW {
            let ai = (cy - info.complete) as usize;
            if ai < info.len as usize {
                next |= 1 << info.available[ai];
            }
        }
    }
    next
}

#[inline]
pub(crate) fn normalize_base(base: u64, height: u8) -> (u64, u8) {
    let mut cleared_rows = 0u8;
    let mut complete = 0u8;
    let mut incomplete = [0u64; 6];
    let mut incomplete_len = 0usize;
    for y in 0..height {
        let row = (base >> (y as u32 * 10)) & FULL_ROW;
        if row == FULL_ROW {
            cleared_rows |= 1 << y;
            complete += 1;
        } else {
            incomplete[incomplete_len] = row;
            incomplete_len += 1;
        }
    }
    let mut board = 0u64;
    for y in 0..complete {
        board |= FULL_ROW << (y as u32 * 10);
    }
    for (i, row) in incomplete[..incomplete_len].iter().enumerate() {
        board |= *row << ((i as u32 + complete as u32) * 10);
    }
    (board, cleared_rows)
}

#[inline]
pub(crate) fn map_original_mask(mask: u64, cleared_rows: u8, height: u8) -> u64 {
    let mut available = [0u8; 6];
    let mut n = 0usize;
    for r in 0..height {
        if cleared_rows & (1 << r) == 0 {
            available[n] = r;
            n += 1;
        }
    }
    let c = cleared_rows.count_ones() as u8;
    let mut out = 0u64;
    for (ai, &r) in available[..n].iter().enumerate() {
        let cy = c + ai as u8;
        let row = (mask >> (r as u32 * 10)) & FULL_ROW;
        out |= row << (cy as u32 * 10);
    }
    out
}

#[inline]
pub(crate) fn advance_cleared(board: u64, current_mask: u64, cleared_rows: u8, height: u8) -> u8 {
    let mut available = [0u8; 6];
    let mut n = 0usize;
    for r in 0..height {
        if cleared_rows & (1 << r) == 0 {
            available[n] = r;
            n += 1;
        }
    }
    let c = cleared_rows.count_ones() as u8;
    let raw = board | current_mask;
    let mut next = cleared_rows;
    for cy in c..height {
        if ((raw >> (cy as u32 * 10)) & FULL_ROW) == FULL_ROW {
            let ai = (cy - c) as usize;
            if ai < n {
                next |= 1 << available[ai];
            }
        }
    }
    next
}

#[inline]
pub(crate) fn floor_mask(lines: u32) -> u64 {
    if lines == 0 {
        0
    } else {
        (1u64 << (lines * 10)) - 1
    }
}
