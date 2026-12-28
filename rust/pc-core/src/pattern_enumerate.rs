use super::*;

const UNKNOWN: u32 = u32::MAX;
const UNPLAYABLE: u32 = u32::MAX - 1;

struct OrderPrefix {
    children: [u32; 7],
    // For a penultimate prefix store its parent's range and the step to replay.
    frontier: std::ops::Range<usize>,
    replay: Option<Piece>,
}

struct PlayableOrders<'a> {
    queues: &'a QueueTrie,
    use_hold: bool,
    depth: u8,
    prefixes: Vec<OrderPrefix>,
    states: Vec<u32>,
    // At most one penultimate frontier occupies the tail of states.
    cached: Option<(u32, usize)>,
    intervals: Vec<(u32, u32)>,
    ranges: Vec<(u32, u32)>,
}

impl<'a> PlayableOrders<'a> {
    fn new(queues: &'a QueueTrie, use_hold: bool, depth: u8) -> Self {
        Self {
            queues,
            use_hold,
            depth,
            prefixes: vec![OrderPrefix {
                children: [UNKNOWN; 7],
                frontier: 0..1,
                replay: None,
            }],
            states: vec![queues.initial_state()],
            cached: None,
            intervals: Vec::new(),
            ranges: Vec::new(),
        }
    }

    #[inline]
    fn advance(&mut self, prefix: u32, piece: Piece, depth: u8) -> Option<u32> {
        let mut child = self.prefixes[prefix as usize].children[piece as usize];
        if child == UNKNOWN {
            child = self.extend(prefix, piece, depth + 1);
            self.prefixes[prefix as usize].children[piece as usize] = child;
        }
        (child != UNPLAYABLE).then_some(child)
    }

    fn frontier(&mut self, prefix: u32) -> std::ops::Range<usize> {
        if let Some((id, start)) = self.cached {
            if id == prefix {
                return start..self.states.len();
            }
            self.states.truncate(start);
            self.cached = None;
        }
        let node = &self.prefixes[prefix as usize];
        let Some(piece) = node.replay else {
            return node.frontier.clone();
        };
        let start = self.states.len();
        self.queues.advance_order(
            &mut self.states,
            node.frontier.clone(),
            piece as u8,
            self.use_hold,
        );
        self.cached = Some((prefix, start));
        start..self.states.len()
    }

    fn extend(&mut self, prefix: u32, piece: Piece, depth: u8) -> u32 {
        let parent = self.frontier(prefix);
        let start = self.states.len();
        self.queues
            .advance_order(&mut self.states, parent.clone(), piece as u8, self.use_hold);
        if self.states.len() == start {
            return UNPLAYABLE;
        }
        // All orders have the same length. Leaf IDs index coverage directly;
        // only internal IDs are ever used to advance another piece.
        if depth == self.depth {
            let offset = self.intervals.len() as u32;
            self.queues
                .collect_order_intervals(&self.states[start..], &mut self.intervals);
            self.states.truncate(start);
            let id = self.ranges.len() as u32;
            self.ranges
                .push((offset, self.intervals.len() as u32 - offset));
            id
        } else {
            let id = self.prefixes.len() as u32;
            let (frontier, replay) = if depth + 1 == self.depth {
                self.cached = Some((id, start));
                (parent, Some(piece))
            } else {
                (start..self.states.len(), None)
            };
            self.prefixes.push(OrderPrefix {
                children: [UNKNOWN; 7],
                frontier,
                replay,
            });
            id
        }
    }
}

impl PcSolver {
    pub fn enumerate_pc_path_packed(
        &mut self,
        initial: u64,
        qbits: &[u64],
        qlens: &[u8],
        use_hold: bool,
    ) -> Result<Vec<([u64; 7], u32)>, PatternRunError> {
        self.geometry_fallback = false;
        if qbits.len() != qlens.len() || qlens.iter().any(|&len| len > 21) {
            return Err(PatternRunError::InvalidInput);
        }
        self.trim_cache_between_requests();
        let initial = initial & board_mask(self.height);
        let empty = (self.height as u32 * 10).saturating_sub(initial.count_ones());
        if empty == 0 || !empty.is_multiple_of(4) {
            return Ok(Vec::new());
        }
        let Some(start_board) = self.initial_search_board(initial) else {
            return Ok(Vec::new());
        };
        let req = (empty / 4) as u8;
        let roots = Self::pattern_multiset_roots(qbits, qlens, req, use_hold);
        if roots.is_empty() {
            return Ok(Vec::new());
        }
        let cleared = crate::dag::full_row_mask(initial, self.height);
        let (dag, roots, _) = self
            .build_multiset_dag(
                start_board,
                &roots,
                &Self::layer_pieces(qbits, qlens, req, use_hold),
            )
            .ok_or(PatternRunError::DagLimitExceeded)?;
        let trie = QueueTrie::new(qbits, qlens).ok_or(PatternRunError::InvalidInput)?;
        if let Some((out, stats)) = crate::geometry::collect_path_geometry(
            self.height,
            initial,
            &dag,
            &roots,
            cleared,
            &trie,
            use_hold,
            req,
            self.geometry_state_budget,
        ) {
            self.reconstruction_visits += stats.visits;
            self.reconstruction_skipped += stats.skipped;
            return Ok(out);
        }
        self.geometry_fallback = true;
        #[cfg(any(test, feature = "research"))]
        let builds = self.pattern_stats.builds;
        let mut solutions = Vec::new();
        let mut offsets = vec![0];
        self.enumerate_pc_pattern_from_dag_into(
            initial,
            req,
            use_hold,
            dag,
            roots,
            trie,
            &mut solutions,
            &mut offsets,
            &mut Vec::new(),
            &mut Vec::new(),
        )?;
        #[cfg(any(test, feature = "research"))]
        {
            self.pattern_stats.path_rebuilds = (self.pattern_stats.builds - builds) as usize;
        }
        Ok(solutions
            .into_iter()
            .zip(offsets.windows(2))
            .map(|(solution, pair)| (solution.masks, pair[1] - pair[0]))
            .collect())
    }

    // Pattern-level broad 4..=6-line compatibility enumeration streamed directly
    // into flat CSR buffers after releasing the DAG and order frontiers.
    #[allow(clippy::too_many_arguments)]
    pub fn enumerate_pc_pattern_csr_into(
        &mut self,
        initial: u64,
        qbits: &[u64],
        qlens: &[u8],
        use_hold: bool,
        out_solutions: &mut Vec<Solution>,
        out_offsets: &mut Vec<u32>,
        out_case_ids: &mut Vec<u32>,
        out_qualities: &mut Vec<u32>,
    ) -> Result<(), PatternRunError> {
        out_solutions.clear();
        out_offsets.clear();
        out_case_ids.clear();
        out_qualities.clear();
        out_offsets.push(0);

        if qbits.len() != qlens.len() || qlens.iter().any(|&len| len > 21) {
            return Err(PatternRunError::InvalidInput);
        }
        self.trim_cache_between_requests();
        let initial = initial & board_mask(self.height);
        let total = self.height as u32 * 10;
        let empty = total.saturating_sub(initial.count_ones());
        if !empty.is_multiple_of(4) {
            return Ok(());
        }
        let Some(start_board) = self.initial_search_board(initial) else {
            return Ok(());
        };
        let req = (empty / 4) as u8;
        if req == 0 {
            return Ok(());
        }
        let roots = Self::pattern_multiset_roots(qbits, qlens, req, use_hold);
        if roots.is_empty() {
            return Ok(());
        }

        let (dag, root_ids, _) = self
            .build_multiset_dag(
                start_board,
                &roots,
                &Self::layer_pieces(qbits, qlens, req, use_hold),
            )
            .ok_or(PatternRunError::DagLimitExceeded)?;
        if root_ids.is_empty() {
            return Ok(());
        }
        self.enumerate_pc_pattern_from_dag_into(
            initial,
            req,
            use_hold,
            dag,
            root_ids,
            QueueTrie::new(qbits, qlens).ok_or(PatternRunError::InvalidInput)?,
            out_solutions,
            out_offsets,
            out_case_ids,
            out_qualities,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn enumerate_pc_pattern_from_dag_into(
        &mut self,
        initial: u64,
        req: u8,
        use_hold: bool,
        dag: FlatDag,
        root_ids: Vec<u32>,
        queue_trie: QueueTrie,
        out_solutions: &mut Vec<Solution>,
        out_offsets: &mut Vec<u32>,
        out_case_ids: &mut Vec<u32>,
        out_qualities: &mut Vec<u32>,
    ) -> Result<(), PatternRunError> {
        let initial_cleared = crate::dag::full_row_mask(initial, self.height);
        let mut compact = FastMap::default();
        let mut orders = PlayableOrders::new(&queue_trie, use_hold, req);
        let root_path_counts =
            crate::order_language::OrderLanguage::path_counts_for_roots(&dag, &root_ids);
        for (root, path_count) in root_ids.into_iter().zip(root_path_counts) {
            let reconstruction = collect_flat_dag_paths_with_memo(
                self.height,
                initial,
                &dag,
                root,
                DagPathState {
                    depth: 0,
                    cleared_rows: initial_cleared,
                    compact: CompactSolution::default(),
                    order: 0,
                },
                path_count >= 100_000,
                &mut compact,
                &mut |id, piece, depth| orders.advance(id, piece, depth),
            );
            self.reconstruction_visits += reconstruction.visits;
            self.reconstruction_skipped += reconstruction.skipped;
        }
        drop(dag);
        if compact.is_empty() {
            return Ok(());
        }

        drop(orders.prefixes);
        drop(orders.states);
        let order_intervals = orders.ranges;
        let interval_arena = orders.intervals;
        let perm = queue_trie.into_permutation();

        // Sort unique geometries up front so edges stream directly into CSR in
        // canonical mask order without storing intermediate per-solution Vecs.
        let mut sol_order: Vec<_> = compact
            .into_iter()
            .map(|(geom, ids)| (geom.masks(self.height), ids))
            .collect();
        sol_order.sort_unstable_by(|a, b| a.0.cmp(&b.0));

        let n_dfs = perm.len();
        let mut diff = vec![0u128; n_dfs + 1];
        let mut dfs_qualities = vec![0u8; n_dfs];
        let mut touched_dfs: Vec<u32> = Vec::new();
        let mut row_buf: Vec<(u32, u32)> = Vec::new();
        out_solutions.reserve(sol_order.len());
        out_offsets.reserve(sol_order.len());

        for (masks, mut order_ids) in sol_order {
            order_ids.sort_unstable();
            order_ids.dedup_by_key(|id| *id >> 4);

            let mut min_lo = u32::MAX;
            let mut max_hi = 0u32;
            let mut total_span = 0usize;
            let mut min_cost = 15;
            for &packed in &order_ids {
                min_cost = min_cost.min((packed & 15) as u8);
                let (start, len) = order_intervals[(packed >> 4) as usize];
                let slice = &interval_arena[start as usize..(start + len) as usize];
                min_lo = min_lo.min(slice[0].0);
                max_hi = max_hi.max(slice[slice.len() - 1].1);
                for &(lo, hi) in slice {
                    total_span += (hi - lo) as usize;
                }
            }
            row_buf.clear();
            let range_len = (max_hi - min_lo) as usize;
            if total_span <= 256 || total_span.saturating_mul(2) <= range_len {
                touched_dfs.clear();
                for &packed in &order_ids {
                    let quality = difficulty_quality((packed & 15) as u8);
                    let (start, len) = order_intervals[(packed >> 4) as usize];
                    for &(lo, hi) in &interval_arena[start as usize..(start + len) as usize] {
                        let qualities = &mut dfs_qualities[lo as usize..hi as usize];
                        for (offset, best) in qualities.iter_mut().enumerate() {
                            if *best == 0 {
                                touched_dfs.push(lo + offset as u32);
                            }
                            *best = (*best).max(quality);
                        }
                    }
                }
                row_buf.reserve(touched_dfs.len());
                for &d in &touched_dfs {
                    let quality = std::mem::take(&mut dfs_qualities[d as usize]);
                    let case = perm[d as usize];
                    row_buf.push((case, quality as u32));
                }
            } else {
                // Deltas can be negative. Each prefix sum has four nonnegative
                // 32-bit counts, so wrapping arithmetic cancels all borrows.
                for &packed in &order_ids {
                    let quality = difficulty_quality((packed & 15) as u8);
                    let unit = 1u128 << ((quality - 1) * 32);
                    let (start, len) = order_intervals[(packed >> 4) as usize];
                    for &(lo, hi) in &interval_arena[start as usize..(start + len) as usize] {
                        diff[lo as usize] = diff[lo as usize].wrapping_add(unit);
                        diff[hi as usize] = diff[hi as usize].wrapping_sub(unit);
                    }
                }
                let mut acc = 0u128;
                let range = min_lo as usize..max_hi as usize;
                let cases = &perm[range.clone()];
                for (delta, &case) in diff[range].iter_mut().zip(cases) {
                    acc = acc.wrapping_add(*delta);
                    *delta = 0;
                    if acc > 0 {
                        row_buf.push((case, 4 - acc.leading_zeros() / 32));
                    }
                }
                diff[max_hi as usize] = 0;
            }
            debug_assert!(!row_buf.is_empty());
            row_buf.sort_unstable_by_key(|&(case, _)| case);
            out_solutions.push(Solution {
                masks,
                order_count: order_ids.len().min(u32::MAX as usize) as u32,
                quality: difficulty_quality(min_cost),
            });
            out_case_ids.reserve(row_buf.len());
            out_qualities.reserve(row_buf.len());
            for &(case, quality) in &row_buf {
                out_case_ids.push(case);
                out_qualities.push(quality);
            }
            out_offsets.push(out_case_ids.len() as u32);
        }
        Ok(())
    }

    pub fn enumerate_pc_pattern_packed(
        &mut self,
        initial: u64,
        qbits: &[u64],
        qlens: &[u8],
        use_hold: bool,
    ) -> Result<Vec<PatternSolutionCoverage>, PatternRunError> {
        let mut solutions = Vec::new();
        let mut offsets = Vec::new();
        let mut case_ids = Vec::new();
        let mut qualities = Vec::new();
        self.enumerate_pc_pattern_csr_into(
            initial,
            qbits,
            qlens,
            use_hold,
            &mut solutions,
            &mut offsets,
            &mut case_ids,
            &mut qualities,
        )?;
        let mut out = Vec::with_capacity(solutions.len());
        for (i, solution) in solutions.into_iter().enumerate() {
            let start = offsets[i] as usize;
            let end = offsets[i + 1] as usize;
            let cases = case_ids[start..end]
                .iter()
                .copied()
                .zip(qualities[start..end].iter().copied())
                .collect();
            out.push(PatternSolutionCoverage { solution, cases });
        }
        Ok(out)
    }
}

#[test]
fn layer_pruning_matches_unrestricted_dag_for_mixed_queues() {
    // An extra I has code zero, so the first two queues have identical bits.
    let queues = [
        "OOOII", "OOOIII", "OOOJI", "OOOII", "OOOI", "OOOIOI", "OOOOO",
    ];
    let bits = queues.map(|q| crate::queue_codec::encode_queue_ascii(q).unwrap());
    let lens = queues.map(|q| q.len() as u8);
    for hold in [false, true] {
        let mut solver = PcSolver::new(2);
        let roots = PcSolver::pattern_multiset_roots(&bits, &lens, 5, hold);
        let (dag, ids, _) = solver
            .build_multiset_dag(0, &roots, &[u32::MAX; 6])
            .unwrap();
        let unpruned_nodes = solver.pattern_stats.nodes_built;
        let mut expected = (Vec::new(), vec![0], Vec::new(), Vec::new());
        solver
            .enumerate_pc_pattern_from_dag_into(
                0,
                5,
                hold,
                dag,
                ids,
                QueueTrie::new(&bits, &lens).unwrap(),
                &mut expected.0,
                &mut expected.1,
                &mut expected.2,
                &mut expected.3,
            )
            .unwrap();
        assert!(!expected.0.is_empty());
        let mut actual = Default::default();
        let (solutions, offsets, cases, counts) = &mut actual;
        solver
            .enumerate_pc_pattern_csr_into(0, &bits, &lens, hold, solutions, offsets, cases, counts)
            .unwrap();
        assert!(solver.pattern_stats.nodes_built < unpruned_nodes);
        assert_eq!(actual, expected);
        let path: Vec<_> = expected
            .0
            .iter()
            .zip(expected.1.windows(2))
            .map(|(s, offsets)| (s.masks, offsets[1] - offsets[0]))
            .collect();
        assert_eq!(
            solver
                .enumerate_pc_path_packed(0, &bits, &lens, hold)
                .unwrap(),
            path
        );
    }
}

#[test]
fn repeated_placements_count_nonadjacent_orders_only_once() {
    // The three O pieces can fill their wells in any order. With Hold the
    // only distinct piece sequences are OOOII, OOIOI and OOIIO.
    let bits = crate::queue_codec::encode_queue_ascii("OOOII").unwrap();
    let rows = PcSolver::new(2)
        .enumerate_pc_pattern_packed(0, &[bits, bits], &[5, 5], true)
        .unwrap();
    assert_eq!(rows.len(), 4);
    for row in rows {
        assert_eq!(row.cases, [(0, 4), (1, 4)]);
        assert_eq!(row.solution.order_count, 3);
    }
}

#[test]
fn penultimate_frontier_is_replayed_after_eviction() {
    let bits = ["IJL", "IJO", "TJS"].map(|q| crate::queue_codec::encode_queue_ascii(q).unwrap());
    let queues = QueueTrie::new(&bits, &[3; 3]).unwrap();
    let mut trie = PlayableOrders::new(&queues, false, 3);
    let i = trie.advance(0, Piece::I, 0).unwrap();
    let ij = trie.advance(i, Piece::J, 1).unwrap();
    let ijl = trie.advance(ij, Piece::L, 2).unwrap();
    let t = trie.advance(0, Piece::T, 0).unwrap();
    let tj = trie.advance(t, Piece::J, 1).unwrap();
    trie.advance(tj, Piece::S, 2).unwrap();
    let ijo = trie.advance(ij, Piece::O, 2).unwrap();
    assert_eq!(trie.advance(ij, Piece::L, 2), Some(ijl));
    assert_eq!(trie.intervals[trie.ranges[ijo as usize].0 as usize], (1, 2));
    // Root, I, T and just the currently cached IJ.
    assert_eq!(trie.states.len(), 4);
}

#[test]
fn playable_order_ranges_match_hold_projection() {
    // All queues and placement orders over three pieces, including repeated
    // pieces, queues ending at internal nodes, and duplicate queues.
    let mut bits = vec![0];
    let mut lens = vec![1];
    let mut orders = vec![(0u64, 0u64)];
    for depth in 1..=6 {
        orders = orders
            .into_iter()
            .flat_map(|(q, o)| (0..3).map(move |p| ((q << 3) | p, (o << 3) | (p + 1))))
            .collect();
        for &(queue, _) in &orders {
            bits.push(queue);
            lens.push(depth);
        }
    }
    let queues = QueueTrie::new(&bits, &lens).unwrap();
    let mut scratch = QueueTrieScratch::new(queues.node_count());
    for use_hold in [false, true] {
        for depth in 1..=6 {
            let mut trie = PlayableOrders::new(&queues, use_hold, depth);
            for &(_, order) in &orders {
                let leaf = (0..depth).try_fold(0, |id, step| {
                    let piece = Piece::from_u8(((order >> (3 * step)) & 7) as u8 - 1).unwrap();
                    trie.advance(id, piece, step)
                });
                let mut actual = vec![0u64; queues.words];
                if let Some(id) = leaf {
                    let (start, len) = trie.ranges[id as usize];
                    for &(lo, hi) in &trie.intervals[start as usize..(start + len) as usize] {
                        for i in lo..hi {
                            actual[i as usize / 64] |= 1 << (i % 64);
                        }
                    }
                }
                let expected = queues.coverage_for_order(order, depth, use_hold, &mut scratch);
                assert_eq!(
                    actual, expected,
                    "order={order:o}, depth={depth}, hold={use_hold}"
                );
            }
        }
    }
}

#[test]
fn exhausted_path_projection_reuses_graph_and_preserves_duplicate_cases() {
    let mut solver = PcSolver::new(2);
    let board = full_board(2) ^ 0x3f ^ (0x3f << 10);
    let bits =
        ["OII", "OOO", "OII", "III"].map(|q| crate::queue_codec::encode_queue_ascii(q).unwrap());
    let expected = solver
        .enumerate_pc_path_packed(board, &bits, &[3; 4], true)
        .unwrap();
    assert!(expected.iter().any(|row| row.1 == 2));
    solver.geometry_state_budget = 0;
    let actual = solver
        .enumerate_pc_path_packed(board, &bits, &[3; 4], true)
        .unwrap();
    assert!(solver.geometry_fallback);
    assert_eq!(actual, expected);
    assert_eq!(solver.pattern_stats.builds, 2);
    assert_eq!(solver.pattern_stats.path_rebuilds, 0);
}
