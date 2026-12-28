use super::*;

// Search topology and solution colouring are deliberately separate.  A DAG
// node contains only information that can affect the future; past piece masks
// are carried by edges and reconstructed after the structural search.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
struct StructuralState {
    board: u64,
    idx: u8,
    hold: u8,
    placed: u8,
}

trait StructuralKey {
    type Key: Copy + Eq + Hash;
    fn make(st: StructuralState) -> Self::Key;
}

struct FastStructuralKey;
impl StructuralKey for FastStructuralKey {
    type Key = u64;
    #[inline]
    fn make(st: StructuralState) -> u64 {
        debug_assert_eq!(st.board >> 40, 0);
        debug_assert!(st.idx < 16);
        debug_assert!(st.hold < 8);
        st.board | ((st.idx as u64) << 40) | ((st.hold as u64) << 44) | ((st.placed as u64) << 47)
    }
}

struct CompatStructuralKey;
impl StructuralKey for CompatStructuralKey {
    type Key = u128;
    #[inline]
    fn make(st: StructuralState) -> u128 {
        (st.board as u128)
            | ((st.idx as u128) << 64)
            | ((st.hold as u128) << 72)
            | ((st.placed as u128) << 80)
    }
}

trait CompletionKey {
    type Key: Copy + Eq + Hash;
    fn make(board: u64, qlen: u8, hold: u8) -> Self::Key;
}

struct FastCompletionKey;
impl CompletionKey for FastCompletionKey {
    type Key = u64;
    #[inline]
    fn make(board: u64, qlen: u8, hold: u8) -> u64 {
        debug_assert_eq!(board >> 40, 0);
        debug_assert!(qlen < 32);
        debug_assert!(hold < 8);
        board | ((qlen as u64) << 40) | ((hold as u64) << 45)
    }
}

struct CompatCompletionKey;
impl CompletionKey for CompatCompletionKey {
    type Key = u128;
    #[inline]
    fn make(board: u64, qlen: u8, hold: u8) -> u128 {
        debug_assert_eq!(board >> 60, 0);
        debug_assert!(qlen < 32);
        debug_assert!(hold < 8);
        (board as u128) | ((qlen as u128) << 60) | ((hold as u128) << 65)
    }
}

impl PcSolver {
    #[inline]
    pub fn valid_packed_queue(qbits: u64, qlen: u8) -> bool {
        if qlen > 21 {
            return false;
        }
        if qlen == 0 {
            return true;
        }
        let mask = (1u64 << (qlen as u32 * 3)) - 1;
        let sevens = qbits & (qbits >> 1) & (qbits >> 2) & 0x1249_2492_4924_9249u64;
        (sevens & mask) == 0
    }

    /// Exact existence if the bounded DFS finishes; None means invalid input or budget exhaustion.
    /// Only placement entries are retained. The incomplete dead memo is local.
    pub fn probe_can_pc_packed(
        &mut self,
        board: u64,
        qbits: u64,
        qlen: u8,
        use_hold: bool,
        budget: u64,
    ) -> Option<bool> {
        if !Self::valid_packed_queue(qbits, qlen) {
            return None;
        }
        self.trim_cache_between_requests();
        self.probe_node_limit = self.nodes.saturating_add(budget);
        self.probe_exhausted = false;
        let result = if self.height <= 4 {
            self.can_pc_packed_with_dead::<FastCompletionKey, true>(
                board,
                qbits,
                qlen,
                use_hold,
                &mut FastSet::default(),
            )
        } else {
            self.can_pc_packed_with_dead::<CompatCompletionKey, true>(
                board,
                qbits,
                qlen,
                use_hold,
                &mut FastSet::default(),
            )
        };
        self.probe_node_limit = u64::MAX;
        if result {
            Some(true)
        } else if self.probe_exhausted {
            None
        } else {
            Some(false)
        }
    }
    pub fn can_pc(&mut self, board: u64, queue: &[Piece], use_hold: bool) -> bool {
        if queue.len() > 21 {
            return false;
        }
        let mut qbits = 0u64;
        for (i, &piece) in queue.iter().enumerate() {
            qbits |= (piece as u64) << (i * 3);
        }
        self.can_pc_validated_packed(board, qbits, queue.len() as u8, use_hold)
    }

    #[cfg(test)]
    pub(super) fn can_pc_packed(
        &mut self,
        board: u64,
        qbits: u64,
        qlen: u8,
        use_hold: bool,
    ) -> bool {
        Self::valid_packed_queue(qbits, qlen)
            && self.can_pc_validated_packed(board, qbits, qlen, use_hold)
    }

    fn can_pc_validated_packed(
        &mut self,
        board: u64,
        qbits: u64,
        qlen: u8,
        use_hold: bool,
    ) -> bool {
        self.trim_cache_between_requests();
        if self.height <= 4 {
            let mut dead: FastSet<u64> = FastSet::default();
            self.can_pc_packed_with_dead::<FastCompletionKey, false>(
                board, qbits, qlen, use_hold, &mut dead,
            )
        } else {
            let mut dead: FastSet<u128> = FastSet::default();
            self.can_pc_packed_with_dead::<CompatCompletionKey, false>(
                board, qbits, qlen, use_hold, &mut dead,
            )
        }
    }

    pub fn can_pc_many_packed(
        &mut self,
        board: u64,
        qbits: &[u64],
        qlens: &[u8],
        use_hold: bool,
        out: &mut [u8],
    ) -> bool {
        if qbits.len() != qlens.len()
            || qbits.len() != out.len()
            || qbits
                .iter()
                .zip(qlens)
                .any(|(&bits, &len)| !Self::valid_packed_queue(bits, len))
        {
            return false;
        }
        // Keep the established 2..=4-line batch path unchanged: a compact
        // u64 dead-state memo is reused across queues but cleared per root.
        if self.height <= 4 {
            let mut dead: FastSet<u64> = FastSet::default();
            for i in 0..qbits.len() {
                self.trim_cache_between_requests();
                dead.clear();
                out[i] = self.can_pc_packed_with_dead::<FastCompletionKey, false>(
                    board, qbits[i], qlens[i], use_hold, &mut dead,
                ) as u8;
            }
        } else {
            // Compatibility mode needs 60 board bits, so its memo key uses
            // u128. Allocation is still reused across the batch and bounded
            // by the hardest single concrete queue.
            let mut dead: FastSet<u128> = FastSet::default();
            for i in 0..qbits.len() {
                self.trim_cache_between_requests();
                dead.clear();
                out[i] = self.can_pc_packed_with_dead::<CompatCompletionKey, false>(
                    board, qbits[i], qlens[i], use_hold, &mut dead,
                ) as u8;
            }
        }
        true
    }

    fn can_pc_packed_with_dead<K: CompletionKey, const BOUNDED: bool>(
        &mut self,
        board: u64,
        qbits: u64,
        qlen: u8,
        use_hold: bool,
        dead: &mut FastSet<K::Key>,
    ) -> bool {
        let board = board & board_mask(self.height);
        let total = self.height as u32 * 10;
        let empty = total.saturating_sub(board.count_ones());
        if !empty.is_multiple_of(4) {
            return false;
        }
        let req = (empty / 4) as u8;
        if qlen < req {
            return false;
        }
        let Some(start_board) = self.initial_search_board(board) else {
            return false;
        };
        self.dfs_packed::<K, BOUNDED>(start_board, qbits, qlen, 7, req, use_hold, dead)
    }

    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn dfs_try_piece<K: CompletionKey, const BOUNDED: bool>(
        &mut self,
        b: u64,
        piece: Piece,
        next_qbits: u64,
        next_qlen: u8,
        next_hold: u8,
        remaining: u8,
        use_hold: bool,
        dead: &mut FastSet<K::Key>,
    ) -> bool {
        if remaining == 1
            && let Some(ok) = self.stage9_can_finish_exact(b, piece)
        {
            return ok;
        }
        if remaining == 2 {
            let next_mask =
                Self::next_piece_mask_packed(next_qbits, next_qlen, next_hold, use_hold);
            if let Some(ok) = self.stage8_pair_exact(b, piece, next_mask) {
                return ok;
            }
        }
        let set = self.placement_set_for_remaining(b, piece, remaining);
        for placement in set.placements.iter() {
            if self.dfs_packed::<K, BOUNDED>(
                placement.board,
                next_qbits,
                next_qlen,
                next_hold,
                remaining - 1,
                use_hold,
                dead,
            ) {
                return true;
            }
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    fn dfs_packed<K: CompletionKey, const BOUNDED: bool>(
        &mut self,
        b: u64,
        qbits: u64,
        qlen: u8,
        hold: u8,
        remaining: u8,
        use_hold: bool,
        dead: &mut FastSet<K::Key>,
    ) -> bool {
        if BOUNDED && self.nodes >= self.probe_node_limit {
            self.probe_exhausted = true;
            return false;
        }
        self.nodes += 1;
        if b == full_board(self.height) {
            return true;
        }
        if remaining == 0 || (self.height as u32 * 10 - b.count_ones()) != remaining as u32 * 4 {
            return false;
        }
        let key = K::make(b, qlen, hold);
        if dead.contains(&key) {
            self.memo_hits += 1;
            return false;
        }
        if qlen > 0 {
            let cur = Self::packed_piece(qbits, 0).unwrap();
            let after_cur_bits = qbits >> 3;
            let after_cur_len = qlen - 1;
            if self.dfs_try_piece::<K, BOUNDED>(
                b,
                cur,
                after_cur_bits,
                after_cur_len,
                hold,
                remaining,
                use_hold,
                dead,
            ) {
                return true;
            }
            if use_hold {
                if hold == 7 {
                    if qlen > 1 {
                        let nxt = Self::packed_piece(qbits, 1).unwrap();
                        if self.dfs_try_piece::<K, BOUNDED>(
                            b,
                            nxt,
                            qbits >> 6,
                            qlen - 2,
                            cur as u8,
                            remaining,
                            use_hold,
                            dead,
                        ) {
                            return true;
                        }
                    }
                } else {
                    let hp = Piece::from_u8(hold).unwrap();
                    if self.dfs_try_piece::<K, BOUNDED>(
                        b,
                        hp,
                        after_cur_bits,
                        after_cur_len,
                        cur as u8,
                        remaining,
                        use_hold,
                        dead,
                    ) {
                        return true;
                    }
                }
            }
        } else if use_hold && hold != 7 && remaining == 1 {
            let hp = Piece::from_u8(hold).unwrap();
            if self.dfs_try_piece::<K, BOUNDED>(b, hp, 0, 0, 7, remaining, use_hold, dead) {
                return true;
            }
        }
        dead.insert(key);
        false
    }
    #[inline]
    fn terminal_saved_piece(queue: &[Piece], next_idx: u8, next_hold: u8) -> u8 {
        let mut saved = 7u8;
        let mut remaining = 0u8;
        if next_hold != 7 {
            saved = next_hold;
            remaining += 1;
        }
        for &piece in &queue[next_idx as usize..] {
            saved = piece as u8;
            remaining += 1;
            if remaining > 1 {
                return 7;
            }
        }
        if remaining == 1 { saved } else { 7 }
    }

    fn ensure_structural_state<K: StructuralKey>(
        st: StructuralState,
        state_ids: &mut FastMap<K::Key, u32>,
        states: &mut Vec<StructuralState>,
        nodes: &mut Vec<FlatDagNode>,
    ) -> u32 {
        let key = K::make(st);
        if let Some(&id) = state_ids.get(&key) {
            return id;
        }
        let id = states.len() as u32;
        state_ids.insert(key, id);
        states.push(st);
        nodes.push(FlatDagNode::default());
        id
    }

    #[allow(clippy::too_many_arguments)]
    fn push_structural_transition<K: StructuralKey>(
        &mut self,
        st: StructuralState,
        piece: Piece,
        next_idx: u8,
        next_hold: u8,
        pl: Placement,
        queue: &[Piece],
        req: u8,
        state_ids: &mut FastMap<K::Key, u32>,
        states: &mut Vec<StructuralState>,
        nodes: &mut Vec<FlatDagNode>,
        edges: &mut Vec<DagEdge>,
    ) {
        let next_placed = st.placed + 1;
        if pl.board == full_board(self.height) {
            if next_placed == req {
                edges.push(DagEdge::new(
                    TERMINAL_NODE,
                    piece,
                    pl.orientation,
                    pl.x,
                    pl.y,
                    Self::terminal_saved_piece(queue, next_idx, next_hold),
                    pl.raw_board,
                    self.height,
                ));
            }
            return;
        }
        if next_placed >= req {
            return;
        }
        let remaining_cells = self.height as u32 * 10 - pl.board.count_ones();
        if remaining_cells != (req - next_placed) as u32 * 4 {
            return;
        }
        let child = Self::ensure_structural_state::<K>(
            StructuralState {
                board: pl.board,
                idx: next_idx,
                hold: next_hold,
                placed: next_placed,
            },
            state_ids,
            states,
            nodes,
        );
        edges.push(DagEdge::new(
            child,
            piece,
            pl.orientation,
            pl.x,
            pl.y,
            7,
            pl.raw_board,
            self.height,
        ));
    }

    // Concrete-queue search and pattern search use the same flat DAG storage.
    // Building iteratively keeps every node's outgoing edges contiguous and
    // avoids recursive child construction plus per-node Vec allocations.
    fn build_structural_dag(
        &mut self,
        initial: u64,
        queue: &[Piece],
        use_hold: bool,
    ) -> Option<(FlatDag, u32, u8, u8)> {
        if self.height <= 4 {
            self.build_structural_dag_keyed::<FastStructuralKey>(initial, queue, use_hold)
        } else {
            self.build_structural_dag_keyed::<CompatStructuralKey>(initial, queue, use_hold)
        }
    }

    fn build_structural_dag_keyed<K: StructuralKey>(
        &mut self,
        initial: u64,
        queue: &[Piece],
        use_hold: bool,
    ) -> Option<(FlatDag, u32, u8, u8)> {
        self.trim_cache_between_requests();
        let initial = initial & board_mask(self.height);
        let total = self.height as u32 * 10;
        let empty = total.saturating_sub(initial.count_ones());
        if !empty.is_multiple_of(4) {
            return None;
        }
        let req = (empty / 4) as u8;
        if queue.len() < req as usize {
            return None;
        }
        let start_board = self.initial_search_board(initial)?;
        let mut initial_cleared = 0u8;
        for y in 0..self.height {
            if row(initial, y) == FULL_ROW {
                initial_cleared |= 1 << y;
            }
        }
        let start = StructuralState {
            board: start_board,
            idx: 0,
            hold: 7,
            placed: 0,
        };
        let mut state_ids = FastMap::default();
        let mut states = Vec::new();
        let mut nodes = Vec::new();
        let mut edges = Vec::new();
        let root =
            Self::ensure_structural_state::<K>(start, &mut state_ids, &mut states, &mut nodes);
        let mut cursor = 0usize;
        while cursor < states.len() {
            let st = states[cursor];
            self.nodes += 1;
            let remaining = req - st.placed;
            let edge_start = edges.len();
            let idx = usize::from(st.idx);
            if let Some(&cur) = queue.get(idx) {
                if self.stage8_pair_allows(
                    st.board,
                    cur,
                    Self::next_piece_mask(queue, st.idx + 1, st.hold, use_hold),
                    remaining,
                ) {
                    let set = self.placement_set_for_remaining(st.board, cur, remaining);
                    for &pl in set.placements.iter() {
                        self.push_structural_transition::<K>(
                            st,
                            cur,
                            st.idx + 1,
                            st.hold,
                            pl,
                            queue,
                            req,
                            &mut state_ids,
                            &mut states,
                            &mut nodes,
                            &mut edges,
                        );
                    }
                }
                if use_hold {
                    if st.hold == 7 {
                        if let Some(&next_piece) = queue.get(idx + 1)
                            && self.stage8_pair_allows(
                                st.board,
                                next_piece,
                                Self::next_piece_mask(queue, st.idx + 2, cur as u8, use_hold),
                                remaining,
                            )
                        {
                            let set =
                                self.placement_set_for_remaining(st.board, next_piece, remaining);
                            for &pl in set.placements.iter() {
                                self.push_structural_transition::<K>(
                                    st,
                                    next_piece,
                                    st.idx + 2,
                                    cur as u8,
                                    pl,
                                    queue,
                                    req,
                                    &mut state_ids,
                                    &mut states,
                                    &mut nodes,
                                    &mut edges,
                                );
                            }
                        }
                    } else {
                        let held = Piece::from_u8(st.hold).unwrap();
                        // Swapping equal piece types is structurally identical
                        // to using the active piece directly, so skip the
                        // duplicate transition instead of hashing every edge.
                        if held != cur
                            && self.stage8_pair_allows(
                                st.board,
                                held,
                                Self::next_piece_mask(queue, st.idx + 1, cur as u8, use_hold),
                                remaining,
                            )
                        {
                            let set = self.placement_set_for_remaining(st.board, held, remaining);
                            for &pl in set.placements.iter() {
                                self.push_structural_transition::<K>(
                                    st,
                                    held,
                                    st.idx + 1,
                                    cur as u8,
                                    pl,
                                    queue,
                                    req,
                                    &mut state_ids,
                                    &mut states,
                                    &mut nodes,
                                    &mut edges,
                                );
                            }
                        }
                    }
                }
            } else if use_hold && st.hold != 7 {
                let held = Piece::from_u8(st.hold).unwrap();
                if self.stage8_pair_allows(st.board, held, 0, remaining) {
                    let set = self.placement_set_for_remaining(st.board, held, remaining);
                    for &pl in set.placements.iter() {
                        self.push_structural_transition::<K>(
                            st,
                            held,
                            st.idx,
                            7,
                            pl,
                            queue,
                            req,
                            &mut state_ids,
                            &mut states,
                            &mut nodes,
                            &mut edges,
                        );
                    }
                }
            }
            nodes[cursor] = FlatDagNode {
                edge_start: edge_start as u32,
                edge_len: (edges.len() - edge_start) as u32,
            };
            cursor += 1;
        }
        let mut dag = FlatDag {
            productive: vec![0u8; nodes.len()],
            nodes,
            edges,
        };
        if !flat_dag_productive(&mut dag, root) {
            None
        } else {
            Some((dag, root, req, initial_cleared))
        }
    }

    pub(super) fn enumerate_compact(
        &mut self,
        initial: u64,
        queue: &[Piece],
        use_hold: bool,
    ) -> FastMap<CompactSolution, Vec<u64>> {
        let Some((dag, root, _, initial_cleared)) =
            self.build_structural_dag(initial, queue, use_hold)
        else {
            return FastMap::default();
        };
        self.reconstruct_compact_orders(initial, &dag, root, initial_cleared)
    }

    fn reconstruct_compact_orders(
        &mut self,
        initial: u64,
        dag: &FlatDag,
        root: u32,
        initial_cleared: u8,
    ) -> FastMap<CompactSolution, Vec<u64>> {
        let mut solutions: FastMap<CompactSolution, Vec<u64>> = FastMap::default();
        let reconstruction = collect_flat_dag_paths(
            self.height,
            initial,
            dag,
            root,
            DagPathState {
                depth: 0,
                cleared_rows: initial_cleared,
                compact: CompactSolution::default(),
                order: 0,
            },
            &mut solutions,
        );
        for orders in solutions.values_mut() {
            if orders.len() > 1 {
                orders.sort_unstable();
                orders.dedup_by_key(|order| *order >> 4);
            }
        }
        self.reconstruction_visits += reconstruction.visits;
        self.reconstruction_skipped += reconstruction.skipped;
        solutions
    }

    fn order_stats(orders: &[u64]) -> (u32, u8) {
        let cost = orders.iter().map(|order| (order & 15) as u8).min().unwrap();
        (orders.len().min(u32::MAX as usize) as u32, cost)
    }

    fn exact_compact_scores(
        &mut self,
        initial: u64,
        queue: &[Piece],
        use_hold: bool,
    ) -> FastMap<CompactSolution, (u32, u8)> {
        self.best_language_nodes = 0;
        self.best_language_fallback = false;
        let Some((dag, root, req, cleared)) = self.build_structural_dag(initial, queue, use_hold)
        else {
            return FastMap::default();
        };
        let compressed = self.best_engine == 1
            || (self.best_engine == 0
                && req >= 6
                && crate::order_language::OrderLanguage::path_count(&dag, &[root]) >= 100_000);
        if compressed {
            if let Some((scores, nodes)) = crate::best_language::collect(
                self.height,
                &dag,
                root,
                initial,
                self.best_language_budget,
            ) {
                self.best_language_nodes = nodes as u32;
                return scores;
            }
            self.best_language_fallback = true;
        }
        self.reconstruct_compact_orders(initial, &dag, root, cleared)
            .into_iter()
            .map(|(color, orders)| (color, Self::order_stats(&orders)))
            .collect()
    }

    // Geometry-only API: order_count and quality are intentionally not evaluated.
    pub fn enumerate_pc_geometry(
        &mut self,
        initial: u64,
        queue: &[Piece],
        use_hold: bool,
    ) -> Vec<Solution> {
        let Some((dag, root, _, cleared)) = self.build_structural_dag(initial, queue, use_hold)
        else {
            return Vec::new();
        };
        let (geometry, stats) =
            crate::geometry::collect_geometry(self.height, initial, &dag, root, cleared);
        self.reconstruction_visits += stats.visits;
        self.reconstruction_skipped += stats.skipped;
        geometry
            .into_iter()
            .map(|colour| Solution {
                masks: colour.masks(self.height),
                order_count: 0,
                quality: 0,
            })
            .collect()
    }

    pub fn enumerate_pc(&mut self, initial: u64, queue: &[Piece], use_hold: bool) -> Vec<Solution> {
        let compact = self.enumerate_compact(initial, queue, use_hold);
        let mut out: Vec<_> = compact
            .into_iter()
            .map(|(solution, orders)| {
                let (order_count, cost) = Self::order_stats(&orders);
                Solution {
                    masks: solution.masks(self.height),
                    order_count,
                    quality: difficulty_quality(cost),
                }
            })
            .collect();
        out.sort_by_key(|solution| solution.masks);
        out
    }

    pub fn best_pc(&mut self, initial: u64, queue: &[Piece], use_hold: bool) -> Option<Solution> {
        self.scored_solutions(initial, queue, use_hold)
            .min_by(Self::preferred_cmp)
            .map(|(solution, _)| solution)
    }

    fn scored_solutions(
        &mut self,
        initial: u64,
        queue: &[Piece],
        use_hold: bool,
    ) -> impl Iterator<Item = (Solution, u8)> {
        let height = self.height;
        self.exact_compact_scores(initial, queue, use_hold)
            .into_iter()
            .map(move |(color, (order_count, cost))| {
                let solution = Solution {
                    masks: color.masks(height),
                    order_count,
                    quality: difficulty_quality(cost),
                };
                (solution, cost)
            })
    }

    fn preferred_cmp(
        (left, a): &(Solution, u8),
        (right, b): &(Solution, u8),
    ) -> std::cmp::Ordering {
        a.cmp(b)
            .then_with(|| right.order_count.cmp(&left.order_count))
            .then_with(|| Self::solution_key_cmp(&left.masks, &right.masks))
    }

    fn write_solution_key(masks: &[u64; 7], output: &mut [u8; 118]) -> usize {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut cursor = 0usize;
        for (piece_index, &mask) in masks.iter().enumerate() {
            if piece_index != 0 {
                output[cursor] = b':';
                cursor += 1;
            }
            if mask == 0 {
                output[cursor] = b'0';
                cursor += 1;
                continue;
            }
            let leading_nibbles = mask.leading_zeros() as usize / 4;
            for nibble_index in leading_nibbles..16 {
                let shift = (15 - nibble_index) * 4;
                output[cursor] = HEX[((mask >> shift) & 0x0f) as usize];
                cursor += 1;
            }
        }
        cursor
    }

    pub(super) fn solution_key_cmp(left: &[u64; 7], right: &[u64; 7]) -> std::cmp::Ordering {
        let mut left_key = [0u8; 118];
        let mut right_key = [0u8; 118];
        let left_len = Self::write_solution_key(left, &mut left_key);
        let right_len = Self::write_solution_key(right, &mut right_key);
        left_key[..left_len].cmp(&right_key[..right_len])
    }

    #[cfg(test)]
    pub(super) fn solution_key(masks: &[u64; 7]) -> String {
        format!(
            "{:x}:{:x}:{:x}:{:x}:{:x}:{:x}:{:x}",
            masks[0], masks[1], masks[2], masks[3], masks[4], masks[5], masks[6]
        )
    }

    pub fn saved_piece_for_solution(queue: &[Piece], solution: &Solution) -> u8 {
        let mut remaining = [0isize; 7];
        for &piece in queue {
            remaining[piece as usize] += 1;
        }
        for piece in Piece::ALL {
            let used = (solution.masks[piece as usize].count_ones() / 4) as isize;
            remaining[piece as usize] -= used;
            if remaining[piece as usize] < 0 {
                return 7;
            }
        }
        let mut saved = 7u8;
        let mut total = 0isize;
        for piece in Piece::ALL {
            let count = remaining[piece as usize];
            total += count;
            if count > 0 {
                if count != 1 || saved != 7 {
                    return 7;
                }
                saved = piece as u8;
            }
        }
        if total == 1 { saved } else { 7 }
    }

    pub fn per_save_best(
        &mut self,
        initial: u64,
        queue: &[Piece],
        use_hold: bool,
    ) -> Vec<(Piece, Solution)> {
        let mut best: [Option<(Solution, u8)>; 7] = [None; 7];
        for candidate in self.scored_solutions(initial, queue, use_hold) {
            let saved = Self::saved_piece_for_solution(queue, &candidate.0);
            if saved >= 7 {
                continue;
            }
            let slot = &mut best[saved as usize];
            if slot
                .as_ref()
                .is_none_or(|current| Self::preferred_cmp(&candidate, current).is_lt())
            {
                *slot = Some(candidate);
            }
        }

        let mut out = Vec::new();
        for saved_piece in Piece::ALL {
            if let Some((solution, _)) = best[saved_piece as usize] {
                out.push((saved_piece, solution));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initially_covered_cells_do_not_add_cost() {
        // The O on the right leaves three covered cells below the overhang.
        // The top I clears it before the bottom I fills those cells.
        let board = full_board(2) ^ (0x30f | (0x378 << 10));
        assert_eq!(crate::dag::covered_cells(board, 0, full_board(2)), 7);
        let mut solver = PcSolver::new(2);
        for engine in [2, 1] {
            solver.best_engine = engine;
            let scores = solver.exact_compact_scores(board, &[Piece::O, Piece::I, Piece::I], false);
            assert_eq!(scores.len(), 1);
            assert_eq!(scores.values().next(), Some(&(1, 0)));
            assert!(!solver.best_language_fallback);
        }
    }

    #[test]
    fn compressed_scores_and_winners_match_full_orders() {
        let board = 0x3c0f03c0f;
        let queue = [
            Piece::O,
            Piece::J,
            Piece::I,
            Piece::L,
            Piece::S,
            Piece::Z,
            Piece::T,
        ];
        let mut solver = PcSolver::new(4);
        solver.best_engine = 2;
        let scores = solver.exact_compact_scores(board, &queue, true);
        assert_eq!(scores.len(), 44);
        let best = solver.best_pc(board, &queue, true);
        let per_save = solver.per_save_best(board, &queue, true);
        solver.best_engine = 1;
        assert_eq!(solver.exact_compact_scores(board, &queue, true), scores);
        assert!(!solver.best_language_fallback);
        assert_eq!(solver.best_pc(board, &queue, true), best);
        assert_eq!(solver.per_save_best(board, &queue, true), per_save);
    }

    #[test]
    fn can_pc_accepts_a_max_length_queue_with_surplus_pieces() {
        let mut solver = PcSolver::new(2);
        let board = full_board(2) ^ (3 | (3 << 10));
        let mut queue = [Piece::I; 21];
        queue[0] = Piece::O;
        assert!(solver.can_pc(board, &queue, false));

        let packed = Piece::O as u64;
        assert!(solver.can_pc_packed(board, packed, 21, false));
        assert_eq!(
            solver.probe_can_pc_packed(board, packed, 21, false, 100),
            Some(true)
        );
        let mut out = [0];
        assert!(solver.can_pc_many_packed(board, &[packed], &[21], false, &mut out));
        assert_eq!(out, [1]);
    }
}
