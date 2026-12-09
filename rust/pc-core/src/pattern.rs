use super::*;

// Compact 16-byte layer entry (zero padding) for board-sorted BFS layers.
#[derive(Clone, Copy, Debug)]
struct LayerNode {
    board: u64,
    remaining_counts: u32,
    node_id: u32,
}

// Reusable 4-byte-per-slot open-addressing index over `next_layer` (6x smaller
// than `FastMap<MultisetState, u32>` and reused across layers to avoid WASM32
// allocator fragmentation).
struct LayerStateTable {
    slots: Vec<u32>,
    mask: usize,
}

impl LayerStateTable {
    fn new() -> Self {
        Self {
            slots: Vec::new(),
            mask: 0,
        }
    }

    #[inline]
    fn hash(board: u64, remaining_counts: u32) -> usize {
        let mut h = board ^ (remaining_counts as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        h ^= h >> 30;
        h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h ^= h >> 27;
        h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
        (h ^ (h >> 31)) as usize
    }

    fn clear(&mut self) {
        self.slots.fill(u32::MAX);
    }

    fn grow(&mut self, layer: &[LayerNode]) {
        let new_cap = (self.slots.len() * 2).max(64);
        let new_mask = new_cap - 1;
        let mut new_slots = vec![u32::MAX; new_cap];
        for (idx, item) in layer.iter().enumerate() {
            let mut pos = Self::hash(item.board, item.remaining_counts) & new_mask;
            while new_slots[pos] != u32::MAX {
                pos = (pos + 1) & new_mask;
            }
            new_slots[pos] = idx as u32;
        }
        self.slots = new_slots;
        self.mask = new_mask;
    }

    #[inline]
    fn get_or_insert(
        &mut self,
        board: u64,
        remaining_counts: u32,
        next_layer: &mut Vec<LayerNode>,
        nodes: &mut Vec<FlatDagNode>,
    ) -> u32 {
        // Keep load factor <= 62.5% (5/8) for short linear probes.
        if (next_layer.len() + 1) * 8 > self.slots.len() * 5 {
            self.grow(next_layer);
        }
        let mut pos = Self::hash(board, remaining_counts) & self.mask;
        loop {
            let entry = self.slots[pos];
            if entry == u32::MAX {
                let idx = next_layer.len() as u32;
                let id = nodes.len() as u32;
                self.slots[pos] = idx;
                next_layer.push(LayerNode {
                    board,
                    remaining_counts,
                    node_id: id,
                });
                nodes.push(FlatDagNode::default());
                return id;
            }
            let existing = next_layer[entry as usize];
            if existing.board == board && existing.remaining_counts == remaining_counts {
                return existing.node_id;
            }
            pos = (pos + 1) & self.mask;
        }
    }
}

pub(crate) struct ProbabilityGeometry {
    dag: std::sync::Arc<ExistDag>,
    roots: Vec<u32>,
}
pub(crate) type ProbabilityKey = (u64, Vec<u32>);

impl PcSolver {
    pub fn clear_probability_session(&mut self) {
        self.probability_dags.clear();
        self.probability_dag_bytes = 0;
    }

    #[inline]
    fn multiset_count(packed: u32, piece: Piece) -> u8 {
        ((packed >> (piece as u32 * 4)) & 0x0f) as u8
    }

    #[inline]
    fn multiset_dec(packed: u32, piece: Piece) -> u32 {
        packed - (1u32 << (piece as u32 * 4))
    }

    #[inline]
    fn multiset_total(mut packed: u32) -> u8 {
        let mut total = 0u8;
        for _ in 0..7 {
            total += (packed & 0x0f) as u8;
            packed >>= 4;
        }
        total
    }

    fn packed_prefix_counts(qbits: u64, take: u8) -> Option<u32> {
        let mut counts = 0u32;
        for index in 0..take {
            let piece = Self::packed_piece(qbits, index)?;
            let shift = piece as u32 * 4;
            let count = ((counts >> shift) & 0x0f) + 1;
            if count > 15 {
                return None;
            }
            counts = (counts & !(0x0f << shift)) | (count << shift);
        }
        Some(counts)
    }

    // After `req` placements, a normal one-slot Hold queue has consumed either
    // req queue items (empty Hold) or req+1 queue items (one item left in Hold).
    // These count roots are therefore a small exact superset of all piece
    // multisets that can participate in a PC. Queue-order validation below
    // removes roots/orders that cannot actually be produced by a concrete case.
    pub fn pattern_multiset_roots(
        qbits: &[u64],
        qlens: &[u8],
        req: u8,
        use_hold: bool,
    ) -> FastSet<u32> {
        let mut roots = FastSet::default();
        for (&bits, &len) in qbits.iter().zip(qlens) {
            if len < req {
                continue;
            }
            if let Some(counts) = Self::packed_prefix_counts(bits, req) {
                roots.insert(counts);
            }
            if use_hold
                && len > req
                && let Some(counts) = Self::packed_prefix_counts(bits, req + 1)
            {
                for piece in Piece::ALL {
                    if Self::multiset_count(counts, piece) > 0 {
                        roots.insert(Self::multiset_dec(counts, piece));
                    }
                }
            }
        }
        roots
    }

    #[inline]
    fn can_finish_last_piece(&mut self, board: u64, piece: Piece) -> bool {
        let full = full_board(self.height);
        if let Some(can) = self.stage9_can_finish_exact(board, piece) {
            can
        } else if let Some(opt_pl) = self.finish_placement_direct(board, piece) {
            opt_pl.is_some_and(|pl| pl.board == full)
        } else {
            self.placement_set(board, piece)
                .placements
                .iter()
                .any(|pl| pl.board == full)
        }
    }

}

#[path = "pattern_dag.rs"]
mod dag;
#[path = "pattern_probability.rs"]
mod probability;
#[path = "pattern_enumerate.rs"]
mod enumerate;
