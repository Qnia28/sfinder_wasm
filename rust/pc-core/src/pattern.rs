use super::*;

// Keep in sync with PatternSearchLimitError in pc-wasm-abi.mjs.
pub(crate) const DEFAULT_DAG_LIMITS: (usize, usize) = (36_000_000, 120_000_000);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PatternRunError {
    InvalidInput,
    DagLimitExceeded,
}

#[cfg(any(test, feature = "research"))]
#[derive(Default, Debug)]
pub struct PatternStats {
    pub builds: u64,
    pub nodes_built: usize,
    pub edges_built: usize,
    pub peak_nodes: usize,
    pub peak_edges: usize,
    pub nodes_compacted: usize,
    pub edges_compacted: usize,
    pub stage7_pruned: usize,
    pub stage7_boards: usize,
    pub path_rebuilds: usize,
    pub language_exceeded_roots: usize,
    pub layers: [LayerStats; 16],
}

#[cfg(any(test, feature = "research"))]
#[derive(Default, Debug)]
pub struct LayerStats {
    pub states: usize,
    pub boards: usize,
    pub edges: usize,
    pub candidates: usize,
}

#[cfg(any(test, feature = "research"))]
impl PatternStats {
    fn layer(&mut self, remaining: u8, states: usize, nodes: usize, edges: usize) {
        let layer = &mut self.layers[remaining as usize];
        layer.states = states;
        layer.edges = edges - self.edges_built;
        self.nodes_built = nodes;
        self.edges_built = edges;
        self.peak_nodes = self.peak_nodes.max(nodes);
        self.peak_edges = self.peak_edges.max(edges);
    }
}

// Compact 16-byte layer entry (zero padding) for board-sorted BFS layers.
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
struct LayerNode {
    board: u64,
    remaining_counts: u32,
    node_id: u32,
}

// Reusable 4-byte-per-slot open-addressing index over `next_layer` (6x smaller
// than `FastMap<MultisetState, u32>` and reused across layers to avoid WASM32
// allocator fragmentation).
#[cfg(test)]
struct LayerStateTable {
    slots: Vec<u32>,
    mask: usize,
}

#[cfg(test)]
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
        max_nodes: usize,
    ) -> Option<u32> {
        // Keep load factor <= 62.5% (5/8) for short linear probes.
        if (next_layer.len() + 1) * 8 > self.slots.len() * 5 {
            self.grow(next_layer);
        }
        let mut pos = Self::hash(board, remaining_counts) & self.mask;
        loop {
            let entry = self.slots[pos];
            if entry == u32::MAX {
                if nodes.len() >= max_nodes {
                    return None;
                }
                let idx = next_layer.len() as u32;
                let id = nodes.len() as u32;
                self.slots[pos] = idx;
                next_layer.push(LayerNode {
                    board,
                    remaining_counts,
                    node_id: id,
                });
                nodes.push(FlatDagNode::default());
                return Some(id);
            }
            let existing = next_layer[entry as usize];
            if existing.board == board && existing.remaining_counts == remaining_counts {
                return Some(existing.node_id);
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
    #[inline]
    fn pattern_dag_limits(&self) -> (usize, usize) {
        #[cfg(any(test, feature = "research"))]
        {
            self.pattern_dag_limits
        }
        #[cfg(not(any(test, feature = "research")))]
        DEFAULT_DAG_LIMITS
    }

    #[cfg(any(test, feature = "research"))]
    pub fn set_pattern_dag_limits(&mut self, max_nodes: usize, max_edges: usize) {
        self.clear_probability_session();
        self.pattern_dag_limits = (max_nodes, max_edges);
    }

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
    fn can_finish_last_piece(&self, board: u64, piece: Piece) -> bool {
        if let Some(can) = self.stage9_can_finish_exact(board, piece) {
            can
        } else {
            self.finish_placement_direct(board, piece)
                .is_some_and(|pl| pl.board == full_board(self.height))
        }
    }
}

#[path = "pattern_dag.rs"]
mod dag;
#[path = "pattern_enumerate.rs"]
mod enumerate;
#[cfg(test)]
#[path = "pattern_dag_legacy.rs"]
mod legacy;
#[path = "pattern_probability.rs"]
mod probability;
