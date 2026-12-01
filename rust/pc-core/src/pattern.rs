use super::*;

// Compatibility-mode pattern enumeration separates geometry from queue order.
// `remaining_counts` packs seven 4-bit piece counters (I,J,L,O,S,T,Z).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
struct MultisetState {
    board: u64,
    remaining_counts: u32,
}

pub(crate) struct ProbabilityGeometry {
    dag: std::sync::Arc<FlatDag>,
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

    fn ensure_multiset_state(
        st: MultisetState,
        state_ids: &mut FastMap<MultisetState, u32>,
        states: &mut Vec<MultisetState>,
        nodes: &mut Vec<FlatDagNode>,
    ) -> u32 {
        if let Some(&id) = state_ids.get(&st) {
            return id;
        }
        let id = states.len() as u32;
        state_ids.insert(st, id);
        states.push(st);
        nodes.push(FlatDagNode::default());
        id
    }

    fn build_multiset_dag(
        &mut self,
        start_board: u64,
        roots: &FastSet<u32>,
    ) -> (FlatDag, Vec<u32>, Vec<u32>) {
        let mut state_ids = FastMap::default();
        let mut states = Vec::new();
        let mut nodes = Vec::new();
        let mut edges = Vec::new();
        let mut root_ids = Vec::with_capacity(roots.len());
        for &remaining_counts in roots {
            root_ids.push(Self::ensure_multiset_state(
                MultisetState {
                    board: start_board,
                    remaining_counts,
                },
                &mut state_ids,
                &mut states,
                &mut nodes,
            ));
        }

        // Iterative construction keeps every node's outgoing edges contiguous
        // in one arena. Child states are queued instead of being recursively
        // built between parent edges.
        let mut cursor = 0usize;
        let mut cur_remaining = 0u8;
        let mut layer_cache: FastMap<(u64, Piece), PlacementSet> = FastMap::default();
        let full = full_board(self.height);
        let total_cells = self.height as u32 * 10;

        while cursor < states.len() {
            let st = states[cursor];
            self.nodes += 1;
            let remaining = Self::multiset_total(st.remaining_counts);
            if remaining != cur_remaining {
                layer_cache.clear();
                cur_remaining = remaining;
            }
            let edge_start = edges.len();
            for piece in Piece::ALL {
                if Self::multiset_count(st.remaining_counts, piece) == 0 {
                    continue;
                }
                let next_counts = Self::multiset_dec(st.remaining_counts, piece);
                if remaining == 1 {
                    if let Some(opt_pl) = self.finish_placement_direct(st.board, piece) {
                        if let Some(pl) = opt_pl
                            && pl.board == full
                        {
                            edges.push(DagEdge {
                                raw_board: pl.raw_board,
                                next: TERMINAL_NODE,
                                piece,
                                orientation: pl.orientation,
                                x: pl.x,
                                y: pl.y,
                                saved: 7,
                            });
                        }
                        continue;
                    }
                    let set = self.placement_set(st.board, piece);
                    for &pl in set.placements.iter() {
                        if pl.board == full {
                            edges.push(DagEdge {
                                raw_board: pl.raw_board,
                                next: TERMINAL_NODE,
                                piece,
                                orientation: pl.orientation,
                                x: pl.x,
                                y: pl.y,
                                saved: 7,
                            });
                        }
                    }
                    continue;
                }
                let last_piece = if remaining == 2 {
                    let next_idx = (next_counts.trailing_zeros() >> 2) as u8;
                    let next_mask = 1u8 << next_idx;
                    if !self.stage8_pair_allows(st.board, piece, next_mask, 2) {
                        continue;
                    }
                    Piece::from_u8(next_idx)
                } else {
                    None
                };
                let set = self.placement_set_with_layer(st.board, piece, &mut layer_cache);
                let expected_cells = (remaining - 1) as u32 * 4;
                for &pl in set.placements.iter() {
                    if pl.board == full {
                        continue;
                    }
                    let remaining_cells = total_cells - pl.board.count_ones();
                    if remaining_cells != expected_cells {
                        continue;
                    }
                    if let Some(lp) = last_piece
                        && !piece_fits_last_4(pl.board, lp, self.height)
                    {
                        continue;
                    } else if last_piece.is_none()
                        && !self.prune
                        && self.height > 4
                        && column_run_reject(pl.board, self.height)
                    {
                        continue;
                    }
                    let child = Self::ensure_multiset_state(
                        MultisetState {
                            board: pl.board,
                            remaining_counts: next_counts,
                        },
                        &mut state_ids,
                        &mut states,
                        &mut nodes,
                    );
                    edges.push(DagEdge {
                        raw_board: pl.raw_board,
                        next: child,
                        piece,
                        orientation: pl.orientation,
                        x: pl.x,
                        y: pl.y,
                        saved: 7,
                    });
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
        for &root in &root_ids {
            flat_dag_productive(&mut dag, root);
        }
        root_ids.retain(|&root| dag.productive[root as usize] == 2);
        let root_counts = root_ids
            .iter()
            .map(|&root| states[root as usize].remaining_counts)
            .collect();
        (dag, root_ids, root_counts)
    }

    pub fn can_pc_pattern_many_packed(
        &mut self,
        initial: u64,
        qbits: &[u64],
        qlens: &[u8],
        use_hold: bool,
        out: &mut [u8],
    ) -> bool {
        if qbits.len() != qlens.len()
            || qbits.len() != out.len()
            || qlens.iter().any(|&len| len > 21)
        {
            return false;
        }
        out.fill(0);
        self.probability_paths = 0;
        self.probability_language_nodes = 0;
        self.probability_fallback = false;
        self.trim_cache_between_requests();
        let total = self.height as u32 * 10;
        let empty = total.saturating_sub(initial.count_ones());
        if !empty.is_multiple_of(4) {
            return true;
        }
        let Some(start_board) = self.initial_search_board(initial) else {
            return true;
        };
        let req = (empty / 4) as u8;
        if req == 0 {
            if initial == full_board(self.height) {
                out.fill(1);
            }
            return true;
        }
        let roots = Self::pattern_multiset_roots(qbits, qlens, req, use_hold);
        if roots.is_empty() {
            return true;
        }
        let mut sorted_roots: Vec<_> = roots.iter().copied().collect();
        sorted_roots.sort_unstable();
        let key = (start_board, sorted_roots);
        let (dag, root_ids) =
            if self.probability_session_depth != 0 && self.probability_dags.contains_key(&key) {
                self.probability_dag_hits += 1;
                let hit = &self.probability_dags[&key];
                (std::sync::Arc::clone(&hit.dag), hit.roots.clone())
            } else {
                let (dag, root_ids, _) = self.build_multiset_dag(start_board, &roots);
                let bytes = dag.nodes.len() * std::mem::size_of::<FlatDagNode>()
                    + dag.edges.len() * std::mem::size_of::<DagEdge>()
                    + dag.productive.len()
                    + (root_ids.len() + key.1.len()) * 4
                    + 128;
                let dag = std::sync::Arc::new(dag);
                if self.probability_session_depth != 0
                    && self.probability_dags.len() < 64
                    && self.probability_dag_bytes + bytes <= 32 * 1024 * 1024
                {
                    self.probability_dag_bytes += bytes;
                    self.probability_dags.insert(
                        key,
                        ProbabilityGeometry {
                            dag: std::sync::Arc::clone(&dag),
                            roots: root_ids.clone(),
                        },
                    );
                }
                (dag, root_ids)
            };
        if root_ids.is_empty() {
            return true;
        }

        let Some(queue_trie) = QueueTrie::new(qbits, qlens) else {
            return false;
        };
        self.probability_paths = crate::order_language::OrderLanguage::path_count(&dag, &root_ids);
        let use_compressed = self.probability_engine == 1
            || (self.probability_engine == 0 && self.probability_paths >= 100_000);
        let compressed = if use_compressed {
            crate::order_language::OrderLanguage::build(
                &dag,
                &root_ids,
                self.probability_node_budget,
            )
            .and_then(|(language, root)| {
                self.probability_language_nodes = language.children.len() as u32;
                queue_trie.coverage_for_language(&language, root, use_hold)
            })
        } else {
            None
        };
        self.probability_fallback = use_compressed && compressed.is_none();
        let covered = if let Some(covered) = compressed {
            covered
        } else {
            // Exact legacy fallback after either additional representation budget.
            let mut orders = FastSet::default();
            for root in root_ids {
                collect_flat_dag_orders(&dag, root, 0, 0, &mut orders);
            }
            let mut scratch = QueueTrieScratch::new(queue_trie.node_count());
            let mut covered = vec![0u64; queue_trie.words];
            let mut covered_count = 0usize;
            for order in orders {
                let bits = queue_trie.coverage_for_order(order, req, use_hold, &mut scratch);
                for (dst, src) in covered.iter_mut().zip(bits) {
                    covered_count += (src & !*dst).count_ones() as usize;
                    *dst |= src;
                }
                if covered_count >= out.len() {
                    break;
                }
            }
            covered
        };
        for (word_index, word) in covered.into_iter().enumerate() {
            let mut bits = word;
            while bits != 0 {
                let bit = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let dfs_idx = word_index * 64 + bit;
                if dfs_idx < queue_trie.perm.len() {
                    let case = queue_trie.perm[dfs_idx] as usize;
                    if case < out.len() {
                        out[case] = 1;
                    }
                }
            }
        }
        true
    }

    /// Exact existence coverage per used-piece multiset (seven 4-bit counters).
    /// No geometric solutions or playable-order counts are reconstructed.
    /// Case IDs retain duplicates and the caller's input order.
    pub fn save_outcomes_pattern_packed(
        &mut self,
        initial: u64,
        qbits: &[u64],
        qlens: &[u8],
        use_hold: bool,
    ) -> Option<Vec<(u32, Vec<u32>)>> {
        if qbits.len() != qlens.len()
            || qbits
                .iter()
                .zip(qlens)
                .any(|(&bits, &len)| !Self::valid_packed_queue(bits, len))
        {
            return None;
        }
        self.trim_cache_between_requests();
        let empty = (self.height as u32 * 10).saturating_sub(initial.count_ones());
        // Match geometric enumeration's convention for a zero-placement PC.
        if empty == 0 || !empty.is_multiple_of(4) {
            return Some(Vec::new());
        }
        let Some(start_board) = self.initial_search_board(initial) else {
            return Some(Vec::new());
        };
        let req = (empty / 4) as u8;
        let roots = Self::pattern_multiset_roots(qbits, qlens, req, use_hold);
        if roots.is_empty() {
            return Some(Vec::new());
        }
        let (dag, root_ids, root_counts) = self.build_multiset_dag(start_board, &roots);
        if root_ids.is_empty() {
            return Some(Vec::new());
        }
        let trie = QueueTrie::new(qbits, qlens)?;
        let compressed = crate::order_language::OrderLanguage::build_separate(
            &dag,
            &root_ids,
            self.probability_node_budget,
        );
        let mut lang_scratch = compressed
            .as_ref()
            .map(|_| LanguageCoverageScratch::new(trie.node_count()));
        let mut covered = vec![0u64; trie.words];
        let mut scratch = None;
        let mut output = Vec::with_capacity(root_ids.len());
        for (index, (&root, &counts)) in root_ids.iter().zip(&root_counts).enumerate() {
            let ok = match (&compressed, &mut lang_scratch) {
                (Some((language, ids)), Some(ls)) => trie
                    .coverage_for_language_into(language, ids[index], use_hold, ls, &mut covered)
                    .is_some(),
                _ => false,
            };
            if !ok {
                covered.fill(0);
                // Budget exhaustion is unknown, never an empty save outcome.
                let scratch =
                    scratch.get_or_insert_with(|| QueueTrieScratch::new(trie.node_count()));
                let mut orders = FastSet::default();
                collect_flat_dag_orders(&dag, root, 0, 0, &mut orders);
                for order in orders {
                    let bits = trie.coverage_for_order(order, req, use_hold, scratch);
                    for (dst, src) in covered.iter_mut().zip(bits) {
                        *dst |= src;
                    }
                }
            }
            let total_set: usize = covered.iter().map(|w| w.count_ones() as usize).sum();
            if total_set == 0 {
                continue;
            }
            let mut cases = Vec::with_capacity(total_set);
            for (word_index, &word_raw) in covered.iter().enumerate() {
                let mut word = word_raw;
                let base = word_index * 64;
                while word != 0 {
                    let bit = word.trailing_zeros() as usize;
                    word &= word - 1;
                    let dfs_idx = base + bit;
                    if let Some(&case) = trie.perm.get(dfs_idx) {
                        cases.push(case);
                    }
                }
            }
            if !cases.is_empty() {
                output.push((counts, cases));
            }
        }
        Some(output)
    }

    pub fn enumerate_pc_path_packed(
        &mut self,
        initial: u64,
        qbits: &[u64],
        qlens: &[u8],
        use_hold: bool,
    ) -> Option<Vec<([u64; 7], u32)>> {
        self.geometry_fallback = false;
        if qbits.len() != qlens.len() || qlens.iter().any(|&len| len > 21) {
            return None;
        }
        self.trim_cache_between_requests();
        let empty = (self.height as u32 * 10).saturating_sub(initial.count_ones());
        if empty == 0 || !empty.is_multiple_of(4) {
            return Some(Vec::new());
        }
        let Some(start_board) = self.initial_search_board(initial) else {
            return Some(Vec::new());
        };
        let roots = Self::pattern_multiset_roots(qbits, qlens, (empty / 4) as u8, use_hold);
        if roots.is_empty() {
            return Some(Vec::new());
        }
        let mut cleared = 0;
        for y in 0..self.height {
            if row(initial, y) == FULL_ROW {
                cleared |= 1 << y;
            }
        }
        let (dag, roots, _) = self.build_multiset_dag(start_board, &roots);
        let trie = QueueTrie::new(qbits, qlens)?;
        if let Some((out, stats)) = crate::geometry::collect_path_geometry(
            self.height,
            &dag,
            &roots,
            cleared,
            &trie,
            use_hold,
            (empty / 4) as u8,
            self.geometry_state_budget,
        ) {
            self.reconstruction_visits += stats.visits;
            self.reconstruction_skipped += stats.skipped;
            return Some(out);
        }
        self.geometry_fallback = true;
        // An exhausted representation budget cannot turn unknown coverage into false.
        drop(dag);
        drop(trie);
        self.enumerate_pc_pattern_packed(initial, qbits, qlens, use_hold)
            .map(|rows| {
                rows.into_iter()
                    .map(|row| (row.solution.masks, row.cases.len() as u32))
                    .collect()
            })
    }

    // Pattern-level compatibility enumeration for broad 4..=6-line queue sets. Geometry is
    // explored once per relevant piece multiset; concrete queues are applied
    // afterwards to the resulting piece orders. This removes the dominant
    // `N queues × enumerate_pc` repetition of the legacy compatibility path.
    pub fn enumerate_pc_pattern_packed(
        &mut self,
        initial: u64,
        qbits: &[u64],
        qlens: &[u8],
        use_hold: bool,
    ) -> Option<Vec<PatternSolutionCoverage>> {
        if qbits.len() != qlens.len() || qlens.iter().any(|&len| len > 21) {
            return None;
        }
        self.trim_cache_between_requests();
        let total = self.height as u32 * 10;
        let empty = total.saturating_sub(initial.count_ones());
        if !empty.is_multiple_of(4) {
            return Some(Vec::new());
        }
        let Some(start_board) = self.initial_search_board(initial) else {
            return Some(Vec::new());
        };
        let req = (empty / 4) as u8;
        if req == 0 {
            return Some(Vec::new());
        }
        let roots = Self::pattern_multiset_roots(qbits, qlens, req, use_hold);
        if roots.is_empty() {
            return Some(Vec::new());
        }

        let mut initial_cleared = 0u8;
        for y in 0..self.height {
            if row(initial, y) == FULL_ROW {
                initial_cleared |= 1 << y;
            }
        }
        let (dag, root_ids, _) = self.build_multiset_dag(start_board, &roots);

        let mut compact = FastMap::default();
        for root in root_ids {
            let reconstruction = collect_flat_dag_paths(
                self.height,
                &dag,
                root,
                DagPathState {
                    depth: 0,
                    cleared_rows: initial_cleared,
                    compact: CompactSolution::default(),
                    order_bits: 0,
                },
                &mut compact,
            );
            self.reconstruction_visits += reconstruction.visits;
            self.reconstruction_skipped += reconstruction.skipped;
        }
        if compact.is_empty() {
            return Some(Vec::new());
        }

        let queue_trie = QueueTrie::new(qbits, qlens)?;
        let mut queue_scratch = QueueTrieScratch::new(queue_trie.node_count());

        // Project all unique playable orders via a shared order-prefix trie into
        // compact merged DFS intervals instead of per-order dense bitmaps.
        let mut order_to_id: FastMap<u64, u32> = FastMap::default();
        let mut unique_orders: Vec<u64> = Vec::new();
        for orders in compact.values() {
            for &order in orders {
                if let std::collections::hash_map::Entry::Vacant(e) = order_to_id.entry(order) {
                    let id = unique_orders.len() as u32;
                    e.insert(id);
                    unique_orders.push(order);
                }
            }
        }

        const NO_ORDER_CHILD: u32 = u32::MAX;
        struct OrderTrieNode {
            children: [u32; 7],
            order_id: u32,
        }
        let mut ot_nodes = vec![OrderTrieNode {
            children: [NO_ORDER_CHILD; 7],
            order_id: u32::MAX,
        }];
        for (id, &order) in unique_orders.iter().enumerate() {
            let mut cur = 0usize;
            let mut valid = true;
            for step in 0..req {
                let code = ((order >> (step as u32 * 3)) & 7) as u8;
                if code == 0 || code > 7 {
                    valid = false;
                    break;
                }
                let p = (code - 1) as usize;
                let next = ot_nodes[cur].children[p];
                if next == NO_ORDER_CHILD {
                    let child = ot_nodes.len() as u32;
                    ot_nodes.push(OrderTrieNode {
                        children: [NO_ORDER_CHILD; 7],
                        order_id: u32::MAX,
                    });
                    ot_nodes[cur].children[p] = child;
                    cur = child as usize;
                } else {
                    cur = next as usize;
                }
            }
            if valid {
                ot_nodes[cur].order_id = id as u32;
            }
        }

        let mut order_intervals: Vec<(u32, u32)> = vec![(0, 0); unique_orders.len()];
        let mut interval_arena: Vec<(u32, u32)> = Vec::new();
        let mut raw_intervals: Vec<(u32, u32)> = Vec::new();
        if !queue_trie.perm.is_empty() {
            let mut frontier_arena: Vec<u32> = vec![queue_trie.initial_state()];
            struct Frame {
                ot_node: usize,
                f_start: usize,
                f_end: usize,
                next_piece: u8,
            }
            let mut frames = Vec::with_capacity(req as usize + 1);
            frames.push(Frame {
                ot_node: 0,
                f_start: 0,
                f_end: 1,
                next_piece: 0,
            });
            while let Some(frame) = frames.last_mut() {
                let ot_node = frame.ot_node;
                if frame.next_piece == 0 && ot_nodes[ot_node].order_id != u32::MAX {
                    let oid = ot_nodes[ot_node].order_id as usize;
                    let start = interval_arena.len() as u32;
                    queue_trie.collect_frontier_intervals(
                        &frontier_arena[frame.f_start..frame.f_end],
                        &mut queue_scratch,
                        &mut raw_intervals,
                        &mut interval_arena,
                    );
                    order_intervals[oid] = (start, interval_arena.len() as u32 - start);
                }
                let mut pushed = false;
                while frame.next_piece < 7 {
                    let p = frame.next_piece;
                    frame.next_piece += 1;
                    let child = ot_nodes[ot_node].children[p as usize];
                    if child == NO_ORDER_CHILD {
                        continue;
                    }
                    let f_start = frame.f_start;
                    let f_end = frame.f_end;
                    let child_start = frontier_arena.len();
                    // Split borrow via indices: read parent slice before appending child.
                    let parent_len = f_end - f_start;
                    let mut parent_copy = [0u32; 64];
                    if parent_len <= parent_copy.len() {
                        parent_copy[..parent_len]
                            .copy_from_slice(&frontier_arena[f_start..f_end]);
                        queue_trie.advance_frontier_into(
                            &parent_copy[..parent_len],
                            p,
                            use_hold,
                            &mut queue_scratch,
                            &mut frontier_arena,
                        );
                    } else {
                        let parent_vec = frontier_arena[f_start..f_end].to_vec();
                        queue_trie.advance_frontier_into(
                            &parent_vec,
                            p,
                            use_hold,
                            &mut queue_scratch,
                            &mut frontier_arena,
                        );
                    }
                    let child_end = frontier_arena.len();
                    if child_end > child_start {
                        frames.push(Frame {
                            ot_node: child as usize,
                            f_start: child_start,
                            f_end: child_end,
                            next_piece: 0,
                        });
                        pushed = true;
                        break;
                    }
                }
                if !pushed {
                    let done = frames.pop().unwrap();
                    frontier_arena.truncate(done.f_start);
                }
            }
        }

        // Accumulate playable-order counts in DFS-index space (difference array
        // for dense solutions, direct touched list for sparse solutions), then
        // map through perm[] once per solution.
        let n_dfs = queue_trie.perm.len();
        let mut diff = vec![0i32; n_dfs + 1];
        let mut dfs_counts = vec![0u32; n_dfs];
        let mut touched_dfs: Vec<u32> = Vec::new();
        let mut out = Vec::with_capacity(compact.len());

        for (solution, orders) in compact {
            let mut min_lo = u32::MAX;
            let mut max_hi = 0u32;
            let mut total_span = 0usize;
            for order in &orders {
                let (start, len) = order_intervals[order_to_id[order] as usize];
                if len == 0 {
                    continue;
                }
                let slice = &interval_arena[start as usize..(start + len) as usize];
                min_lo = min_lo.min(slice[0].0);
                max_hi = max_hi.max(slice[slice.len() - 1].1);
                for &(lo, hi) in slice {
                    total_span += (hi - lo) as usize;
                }
            }
            if total_span == 0 {
                continue;
            }
            let range_len = (max_hi - min_lo) as usize;
            let mut cases = if total_span <= 256 || total_span.saturating_mul(2) <= range_len {
                touched_dfs.clear();
                for order in &orders {
                    let (start, len) = order_intervals[order_to_id[order] as usize];
                    for &(lo, hi) in &interval_arena[start as usize..(start + len) as usize] {
                        for d in lo as usize..hi as usize {
                            if dfs_counts[d] == 0 {
                                touched_dfs.push(d as u32);
                            }
                            dfs_counts[d] = dfs_counts[d].saturating_add(1);
                        }
                    }
                }
                let mut v = Vec::with_capacity(touched_dfs.len());
                for &d in &touched_dfs {
                    let c = dfs_counts[d as usize];
                    dfs_counts[d as usize] = 0;
                    let case = queue_trie.perm[d as usize];
                    if (case as usize) < qbits.len() {
                        v.push((case, c));
                    }
                }
                v
            } else {
                for order in &orders {
                    let (start, len) = order_intervals[order_to_id[order] as usize];
                    for &(lo, hi) in &interval_arena[start as usize..(start + len) as usize] {
                        diff[lo as usize] += 1;
                        diff[hi as usize] -= 1;
                    }
                }
                let mut v = Vec::new();
                let mut acc = 0i32;
                for d in min_lo as usize..max_hi as usize {
                    acc += diff[d];
                    diff[d] = 0;
                    if acc > 0 {
                        let case = queue_trie.perm[d];
                        if (case as usize) < qbits.len() {
                            v.push((case, acc as u32));
                        }
                    }
                }
                diff[max_hi as usize] = 0;
                v
            };
            if cases.is_empty() {
                continue;
            }
            cases.sort_unstable_by_key(|&(case, _)| case);
            out.push(PatternSolutionCoverage {
                solution: Solution {
                    masks: solution.masks(self.height),
                    order_count: orders.len().min(u32::MAX as usize) as u32,
                },
                cases,
            });
        }
        out.sort_by_key(|entry| entry.solution.masks);
        Some(out)
    }
}
