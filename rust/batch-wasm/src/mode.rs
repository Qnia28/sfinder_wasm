use pc_core::{Physics, Piece, normalize_after_placement};

use crate::clear_map::{advance_cleared, map_original_mask, normalize_base};
use crate::common::{BatchOperation, BatchVariant, cached_tspin_kind};

#[derive(Clone, Copy)]
pub(crate) struct Mode(u8);

impl Mode {
    pub(crate) fn from_code(code: u32) -> Option<Self> {
        (code <= 15).then_some(Self(code as u8))
    }

    #[inline]
    pub(crate) fn needs_spin(self) -> bool {
        matches!(self.0, 11..=15)
    }

    #[inline]
    pub(crate) fn spin_kind(
        self,
        board: u64,
        piece: Piece,
        cells: u64,
        height: u8,
        physics: Physics,
        cleared: bool,
    ) -> u8 {
        if self.needs_spin() && piece == Piece::T && cleared {
            cached_tspin_kind(board, cells, height, physics)
        } else {
            0
        }
    }

    #[inline]
    pub(crate) fn step(
        self,
        state: u8,
        piece: Piece,
        clear: u8,
        spin: u8,
        pc_after: bool,
    ) -> Option<u8> {
        let mode = self.0;
        match mode {
            0 | 2 => Some(state),
            1 => Some(state | ((piece == Piece::I && clear == 4) as u8)),
            3..=10 => {
                let slot = mode - 3;
                let req = slot / 2 + 1;
                let allows_pc = slot & 1 != 0;
                if clear != 0 && clear < req && !(allows_pc && pc_after) {
                    None
                } else {
                    Some(state)
                }
            }
            11 => Some(state | ((clear > 0 && piece == Piece::T && spin > 0) as u8)),
            12 => Some(state | ((clear >= 1 && piece == Piece::T && spin == 2) as u8)),
            13 => Some(state | ((clear >= 2 && piece == Piece::T && spin == 2) as u8)),
            14 => Some(state | ((clear >= 3 && piece == Piece::T && spin == 2) as u8)),
            15 => {
                if clear != 0
                    && !(piece == Piece::I && clear == 4)
                    && !(piece == Piece::T && spin > 0)
                {
                    None
                } else {
                    Some(state)
                }
            }
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn terminal_accepts(self, state: u8, last_piece: u8, last_clear: u8) -> bool {
        match self.0 {
            0 | 3..=10 | 15 => true,
            1 | 11..=14 => state != 0,
            2 => last_piece == Piece::I as u8 && last_clear == 4,
            _ => false,
        }
    }

    #[cfg(any(test, feature = "research"))]
    pub(crate) fn variant_accepts(
        self,
        operations: &[BatchOperation],
        ids: u64,
        clears: u64,
        tspins: u32,
        pc_mask: u16,
        depth: u8,
    ) -> bool {
        let mode = self.0;
        if mode == 0 {
            return true;
        }
        let mut hit = false;
        for i in 0..depth as usize {
            let id = ((ids >> (i * 4)) & 0xf) as usize;
            let piece = operations[id].piece;
            let clear = ((clears >> (i * 3)) & 7) as u8;
            let spin = ((tspins >> (i * 2)) & 3) as u8;
            let pc_after = pc_mask & (1 << i) != 0;
            match mode {
                1 => hit |= piece == Piece::I && clear == 4,
                2 => {
                    if i + 1 == depth as usize {
                        return piece == Piece::I && clear == 4;
                    }
                }
                3..=10 => {
                    let slot = mode - 3;
                    let req = slot / 2 + 1;
                    let allows_pc = slot & 1 != 0;
                    if clear != 0 && clear < req && !(allows_pc && pc_after) {
                        return false;
                    }
                }
                11 => hit |= clear > 0 && piece == Piece::T && spin > 0,
                12 => hit |= clear >= 1 && piece == Piece::T && spin == 2,
                13 => hit |= clear >= 2 && piece == Piece::T && spin == 2,
                14 => hit |= clear >= 3 && piece == Piece::T && spin == 2,
                15 => {
                    if clear != 0
                        && !(piece == Piece::I && clear == 4)
                        && !(piece == Piece::T && spin > 0)
                    {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        match mode {
            1 | 11..=14 => hit,
            2 => false,
            3..=10 | 15 => true,
            _ => false,
        }
    }
}

pub(crate) fn annotate_variant_tspins(
    variant: &mut BatchVariant,
    operations: &[BatchOperation],
    base: u64,
    height: u8,
    physics: Physics,
) {
    let (mut board, mut cleared_rows) = normalize_base(base, height);
    let mut tspins = 0u32;
    for i in 0..operations.len() {
        let id = ((variant.ids >> (i * 4)) & 0xf) as usize;
        let op = operations[id];
        let cells = map_original_mask(op.mask, cleared_rows, height);
        let next_cleared = advance_cleared(board, cells, cleared_rows, height);
        let new_lines = next_cleared.count_ones() - cleared_rows.count_ones();
        if op.piece == Piece::T && new_lines > 0 {
            let spin = cached_tspin_kind(board, cells, height, physics);
            tspins |= (spin as u32) << (i * 2);
        }
        board = normalize_after_placement(board | cells, height);
        cleared_rows = next_cleared;
    }
    variant.tspins = tspins;
}
