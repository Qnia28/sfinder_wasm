use super::*;

impl PcSolver {
    pub fn can_pc_pattern_many_packed(
        &mut self,
        initial: u64,
        qbits: &[u64],
        qlens: &[u8],
        use_hold: bool,
        out: &mut [u8],
    ) -> Result<(), PatternRunError> {
        if qbits.len() != qlens.len()
            || qbits.len() != out.len()
            || qlens.iter().any(|&len| len > 21)
        {
            return Err(PatternRunError::InvalidInput);
        }
        out.fill(0);
        self.probability_paths = 0;
        self.probability_language_nodes = 0;
        self.probability_fallback = false;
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
            if initial == full_board(self.height) {
                out.fill(1);
            }
            return Ok(());
        }
        let roots = Self::pattern_multiset_roots(qbits, qlens, req, use_hold);
        if roots.is_empty() {
            return Ok(());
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
                let (dag, root_ids, _) = self
                    .build_existence_dag(start_board, &roots)
                    .ok_or(PatternRunError::DagLimitExceeded)?;
                let bytes = dag.nodes.len() * std::mem::size_of::<FlatDagNode>()
                    + dag.edges.len() * std::mem::size_of::<ExistEdge>()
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
            return Ok(());
        }

        let queue_trie = QueueTrie::new(qbits, qlens).ok_or(PatternRunError::InvalidInput)?;
        self.probability_paths =
            crate::order_language::OrderLanguage::path_count_exist(&dag, &root_ids);
        let use_compressed = self.probability_engine == 1
            || (self.probability_engine == 0 && self.probability_paths >= 100_000);
        let compressed = if use_compressed {
            crate::order_language::OrderLanguage::build_exist(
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
                collect_exist_dag_orders(&dag, root, 0, 0, &mut orders);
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
        Ok(())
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
    ) -> Result<Vec<(u32, Vec<u32>)>, PatternRunError> {
        if qbits.len() != qlens.len()
            || qbits
                .iter()
                .zip(qlens)
                .any(|(&bits, &len)| !Self::valid_packed_queue(bits, len))
        {
            return Err(PatternRunError::InvalidInput);
        }
        self.trim_cache_between_requests();
        let initial = initial & board_mask(self.height);
        let empty = (self.height as u32 * 10).saturating_sub(initial.count_ones());
        // Match geometric enumeration's convention for a zero-placement PC.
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
        let (dag, root_ids, root_counts) = self
            .build_existence_dag(start_board, &roots)
            .ok_or(PatternRunError::DagLimitExceeded)?;
        if root_ids.is_empty() {
            return Ok(Vec::new());
        }
        let trie = QueueTrie::new(qbits, qlens).ok_or(PatternRunError::InvalidInput)?;
        let compressed = crate::order_language::OrderLanguage::build_separate_exist(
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
                collect_exist_dag_orders(&dag, root, 0, 0, &mut orders);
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
        Ok(output)
    }

}
