use super::*;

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
        let roots = Self::pattern_multiset_roots(qbits, qlens, (empty / 4) as u8, use_hold);
        if roots.is_empty() {
            return Ok(Vec::new());
        }
        let cleared = crate::dag::full_row_mask(initial, self.height);
        let (dag, roots, _) = self
            .build_multiset_dag(start_board, &roots)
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
            (empty / 4) as u8,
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
            (empty / 4) as u8,
            use_hold,
            dag,
            roots,
            || Some(trie),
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
    // into flat CSR buffers to avoid per-solution Vec allocations, double
    // copies at the WASM boundary, and overlapping peak memory with the DAG.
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
        out_order_counts: &mut Vec<u32>,
    ) -> Result<(), PatternRunError> {
        out_solutions.clear();
        out_offsets.clear();
        out_case_ids.clear();
        out_order_counts.clear();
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
            .build_multiset_dag(start_board, &roots)
            .ok_or(PatternRunError::DagLimitExceeded)?;
        self.enumerate_pc_pattern_from_dag_into(
            initial,
            req,
            use_hold,
            dag,
            root_ids,
            || QueueTrie::new(qbits, qlens),
            out_solutions,
            out_offsets,
            out_case_ids,
            out_order_counts,
        )
    }

    // Path already owns its trie. Normal CSR enumeration can still defer
    // allocating it until the graph has been released.
    #[allow(clippy::too_many_arguments)]
    fn enumerate_pc_pattern_from_dag_into(
        &mut self,
        initial: u64,
        req: u8,
        use_hold: bool,
        dag: FlatDag,
        root_ids: Vec<u32>,
        trie: impl FnOnce() -> Option<QueueTrie>,
        out_solutions: &mut Vec<Solution>,
        out_offsets: &mut Vec<u32>,
        out_case_ids: &mut Vec<u32>,
        out_order_counts: &mut Vec<u32>,
    ) -> Result<(), PatternRunError> {
        let initial_cleared = crate::dag::full_row_mask(initial, self.height);
        let mut compact: FastMap<CompactSolution, Vec<u64>> = FastMap::default();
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
                    order_bits: 0,
                },
                path_count >= 100_000,
                &mut compact,
            );
            self.reconstruction_visits += reconstruction.visits;
            self.reconstruction_skipped += reconstruction.skipped;
        }
        // Release the DAG before building the order trie and output CSR.
        drop(dag);
        if compact.is_empty() {
            return Ok(());
        }

        let queue_trie = trie().ok_or(PatternRunError::InvalidInput)?;
        let mut queue_scratch = QueueTrieScratch::new(queue_trie.node_count());

        // Deduplicate per-solution order lists into one flat CSR and map every
        // order to its dense ID once so coverage accumulation has zero hash lookups.
        let mut order_to_id: FastMap<u64, u32> = FastMap::default();
        let mut unique_orders: Vec<u64> = Vec::new();
        let mut sol_geometries: Vec<CompactSolution> = Vec::with_capacity(compact.len());
        let mut sol_order_offsets: Vec<u32> = Vec::with_capacity(compact.len() + 1);
        let mut sol_order_ids: Vec<u32> = Vec::new();
        sol_order_offsets.push(0);
        for (solution, mut orders) in compact {
            if orders.len() > 1 {
                orders.sort_unstable();
                orders.dedup();
            }
            sol_geometries.push(solution);
            for order in orders {
                let id = match order_to_id.entry(order) {
                    std::collections::hash_map::Entry::Occupied(e) => *e.get(),
                    std::collections::hash_map::Entry::Vacant(e) => {
                        let id = unique_orders.len() as u32;
                        e.insert(id);
                        unique_orders.push(order);
                        id
                    }
                };
                sol_order_ids.push(id);
            }
            sol_order_offsets.push(sol_order_ids.len() as u32);
        }
        drop(order_to_id);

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
        let unique_order_count = unique_orders.len();
        drop(unique_orders);

        let mut order_intervals: Vec<(u32, u32)> = vec![(0, 0); unique_order_count];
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
                    let parent_len = f_end - f_start;
                    let mut parent_copy = [0u32; 64];
                    if parent_len <= parent_copy.len() {
                        parent_copy[..parent_len].copy_from_slice(&frontier_arena[f_start..f_end]);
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
        drop(ot_nodes);
        drop(queue_scratch);
        drop(raw_intervals);

        // Sort unique geometries up front so edges stream directly into CSR in
        // canonical mask order without storing intermediate per-solution Vecs.
        let mut sol_order: Vec<([u64; 7], u32)> = sol_geometries
            .into_iter()
            .enumerate()
            .map(|(i, geom)| (geom.masks(self.height), i as u32))
            .collect();
        sol_order.sort_unstable_by_key(|&(masks, _)| masks);

        let n_dfs = queue_trie.perm.len();
        let mut diff = vec![0i32; n_dfs + 1];
        let mut dfs_counts = vec![0u32; n_dfs];
        let mut touched_dfs: Vec<u32> = Vec::new();
        let mut row_buf: Vec<(u32, u32)> = Vec::new();
        out_solutions.reserve(sol_order.len());
        out_offsets.reserve(sol_order.len());

        for (masks, si_u32) in sol_order {
            let si = si_u32 as usize;
            let o_start = sol_order_offsets[si] as usize;
            let o_end = sol_order_offsets[si + 1] as usize;
            let order_ids = &sol_order_ids[o_start..o_end];

            let mut min_lo = u32::MAX;
            let mut max_hi = 0u32;
            let mut total_span = 0usize;
            for &oid in order_ids {
                let (start, len) = order_intervals[oid as usize];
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
            row_buf.clear();
            let range_len = (max_hi - min_lo) as usize;
            if total_span <= 256 || total_span.saturating_mul(2) <= range_len {
                touched_dfs.clear();
                for &oid in order_ids {
                    let (start, len) = order_intervals[oid as usize];
                    for &(lo, hi) in &interval_arena[start as usize..(start + len) as usize] {
                        let counts = &mut dfs_counts[lo as usize..hi as usize];
                        for (offset, count) in counts.iter_mut().enumerate() {
                            if *count == 0 {
                                touched_dfs.push(lo + offset as u32);
                            }
                            *count = count.saturating_add(1);
                        }
                    }
                }
                row_buf.reserve(touched_dfs.len());
                for &d in &touched_dfs {
                    let c = dfs_counts[d as usize];
                    dfs_counts[d as usize] = 0;
                    let case = queue_trie.perm[d as usize];
                    row_buf.push((case, c));
                }
            } else {
                for &oid in order_ids {
                    let (start, len) = order_intervals[oid as usize];
                    for &(lo, hi) in &interval_arena[start as usize..(start + len) as usize] {
                        diff[lo as usize] += 1;
                        diff[hi as usize] -= 1;
                    }
                }
                let mut acc = 0i32;
                let range = min_lo as usize..max_hi as usize;
                let cases = &queue_trie.perm[range.clone()];
                for (delta, &case) in diff[range].iter_mut().zip(cases) {
                    acc += *delta;
                    *delta = 0;
                    if acc > 0 {
                        row_buf.push((case, acc as u32));
                    }
                }
                diff[max_hi as usize] = 0;
            }
            if row_buf.is_empty() {
                continue;
            }
            row_buf.sort_unstable_by_key(|&(case, _)| case);
            out_solutions.push(Solution {
                masks,
                order_count: order_ids.len().min(u32::MAX as usize) as u32,
            });
            out_case_ids.reserve(row_buf.len());
            out_order_counts.reserve(row_buf.len());
            for &(case, c) in &row_buf {
                out_case_ids.push(case);
                out_order_counts.push(c);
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
        let mut order_counts = Vec::new();
        self.enumerate_pc_pattern_csr_into(
            initial,
            qbits,
            qlens,
            use_hold,
            &mut solutions,
            &mut offsets,
            &mut case_ids,
            &mut order_counts,
        )?;
        let mut out = Vec::with_capacity(solutions.len());
        for (i, solution) in solutions.into_iter().enumerate() {
            let start = offsets[i] as usize;
            let end = offsets[i + 1] as usize;
            let cases = case_ids[start..end]
                .iter()
                .copied()
                .zip(order_counts[start..end].iter().copied())
                .collect();
            out.push(PatternSolutionCoverage { solution, cases });
        }
        Ok(out)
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
