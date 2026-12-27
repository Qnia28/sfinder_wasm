use super::*;

#[derive(Default)]
pub(super) struct Layer {
    pub boards: Vec<u64>,
    pub offsets: Vec<u32>,
    pub states: Vec<(u32, u32)>,
    pub stage7: Vec<Stage7>,
}

#[derive(Default)]
pub(super) enum Stage7 {
    #[default]
    Unchecked,
    Unknown,
    Known([Option<[u8; 7]>; 7]),
}

impl Stage7 {
    pub fn masks(&mut self, solver: &mut PcSolver, board: u64, piece: Piece) -> Option<[u8; 7]> {
        if matches!(self, Self::Unchecked) {
            *self = if solver.stage8_oracle_entries() == 0 || solver.tail_board4(board).is_none() {
                Self::Unknown
            } else {
                Self::Known([None; 7])
            };
        }
        let Self::Known(entries) = self else {
            return None;
        };
        let entry = &mut entries[piece as usize];
        if let Some(masks) = *entry {
            return Some(masks);
        }
        let mut union = [0; 7];
        let set = solver.placement_set(board, piece);
        for pl in set.placements.iter() {
            if solver.height as u32 * 10 - pl.board.count_ones() != 8 {
                continue;
            }
            let Some(masks) = solver.stage8_pair_masks_exact(pl.board) else {
                *self = Self::Unknown;
                return None;
            };
            for (dst, src) in union.iter_mut().zip(masks) {
                *dst |= src;
            }
        }
        *entry = Some(union);
        Some(union)
    }

    pub fn allows(&mut self, solver: &mut PcSolver, board: u64, counts: u32) -> bool {
        for piece in Piece::ALL {
            if PcSolver::multiset_count(counts, piece) == 0 {
                continue;
            }
            let Some(masks) = self.masks(solver, board, piece) else {
                return true;
            };
            let (a, b) = pair(PcSolver::multiset_dec(counts, piece));
            if masks[a] & (1 << b) != 0 || masks[b] & (1 << a) != 0 {
                return true;
            }
        }
        false
    }
}

#[inline]
pub(super) fn pair(counts: u32) -> (usize, usize) {
    let a = (counts.trailing_zeros() >> 2) as usize;
    let rest = counts - (1 << (a * 4));
    (a, (rest.trailing_zeros() >> 2) as usize)
}

// Discovery order fixes the node ID. Scatter into board order only after
// deduplication, when the open-addressing index is no longer needed.
#[derive(Default)]
pub(super) struct LayerIndex {
    board_ids: FastMap<u64, u32>,
    keys: Vec<(u32, u32)>,
    slots: Vec<u32>,
    base: u32,
}

impl LayerIndex {
    pub fn begin(&mut self, layer: &mut Layer, base: usize) {
        layer.boards.clear();
        layer.offsets.clear();
        layer.states.clear();
        self.board_ids.clear();
        self.keys.clear();
        self.slots.fill(u32::MAX);
        self.base = base as u32;
    }

    #[inline]
    pub fn board(&mut self, layer: &mut Layer, board: u64, stage7: bool) -> u32 {
        *self.board_ids.entry(board).or_insert_with(|| {
            let id = layer.boards.len() as u32;
            layer.boards.push(board);
            layer.offsets.push(0);
            if stage7 {
                layer.stage7.push(Stage7::Unchecked);
            }
            id
        })
    }

    #[inline]
    fn hash((board, counts): (u32, u32)) -> usize {
        let mut h = (u64::from(board) << 32) | u64::from(counts);
        h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (h ^ (h >> 31)) as usize
    }

    fn grow(&mut self) {
        let capacity = (self.slots.len() * 2).max(64);
        self.slots = vec![u32::MAX; capacity];
        for (i, &key) in self.keys.iter().enumerate() {
            let mut slot = Self::hash(key) & (capacity - 1);
            while self.slots[slot] != u32::MAX {
                slot = (slot + 1) & (capacity - 1);
            }
            self.slots[slot] = i as u32;
        }
    }

    #[inline]
    pub fn child<const CHECK: bool>(
        &mut self,
        layer: &mut Layer,
        nodes: &mut Vec<FlatDagNode>,
        max_nodes: usize,
        board: u32,
        counts: u32,
    ) -> Option<u32> {
        if (self.keys.len() + 1) * 8 > self.slots.len() * 5 {
            self.grow();
        }
        let key = (board, counts);
        let mask = self.slots.len() - 1;
        let mut slot = Self::hash(key) & mask;
        loop {
            let i = self.slots[slot];
            if i == u32::MAX {
                if CHECK && nodes.len() >= max_nodes {
                    return None;
                }
                let id = nodes.len() as u32;
                self.slots[slot] = self.keys.len() as u32;
                self.keys.push(key);
                layer.offsets[board as usize] += 1;
                push_dag(nodes, FlatDagNode::default(), max_nodes);
                return Some(id);
            }
            if self.keys[i as usize] == key {
                return Some(self.base + i);
            }
            slot = (slot + 1) & mask;
        }
    }

    pub fn group(&self, layer: &mut Layer) {
        let mut end = 0;
        for count in &mut layer.offsets {
            end += *count;
            *count = end;
        }
        layer.offsets.push(end);
        layer.states.resize(self.keys.len(), (0, 0));
        for (i, &(board, counts)) in self.keys.iter().enumerate().rev() {
            let cursor = &mut layer.offsets[board as usize];
            *cursor -= 1;
            layer.states[*cursor as usize] = (counts, self.base + i as u32);
        }
    }
}
