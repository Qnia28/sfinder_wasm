use super::*;
use crate::order_language::OrderLanguage;
use std::sync::Arc;

const SESSION_DAG_BYTES: usize = 32 * 1024 * 1024;

struct RootCoverage<'a> {
    trie: &'a QueueTrie,
    language: OrderLanguage,
    compressed: LanguageCoverageScratch,
    exact: Option<QueueTrieScratch>,
    req: u8,
    use_hold: bool,
}

impl<'a> RootCoverage<'a> {
    fn new(trie: &'a QueueTrie, language: OrderLanguage, req: u8, use_hold: bool) -> Self {
        Self {
            trie,
            language,
            compressed: LanguageCoverageScratch::new(trie.node_count()),
            exact: None,
            req,
            use_hold,
        }
    }

    fn cover(
        &mut self,
        dag: &ExistDag,
        root: u32,
        language_id: Option<u32>,
        covered: &mut [u64],
    ) -> bool {
        if let Some(id) = language_id
            && self
                .trie
                .coverage_for_language_into(
                    &self.language,
                    id,
                    self.use_hold,
                    &mut self.compressed,
                    covered,
                )
                .is_some()
        {
            return true;
        }
        // A traversal may have set a partial bitmap before exhausting its budget.
        covered.fill(0);
        let scratch = self
            .exact
            .get_or_insert_with(|| QueueTrieScratch::new(self.trie.node_count()));
        let mut orders = FastSet::default();
        collect_exist_dag_orders(dag, root, 0, 0, &mut orders);
        for order in orders {
            let bits = self
                .trie
                .coverage_for_order(order, self.req, self.use_hold, scratch);
            for (dst, src) in covered.iter_mut().zip(bits) {
                *dst |= src;
            }
        }
        false
    }
}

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
        #[cfg(any(test, feature = "research"))]
        {
            self.pattern_stats.language_exceeded_roots = 0;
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
                (Arc::clone(&hit.dag), hit.roots.clone())
            } else {
                let (dag, root_ids, _) = self
                    .build_existence_dag(start_board, &roots)
                    .ok_or(PatternRunError::DagLimitExceeded)?;
                let dag = Arc::new(dag);
                if self.probability_session_depth != 0 {
                    self.cache_probability_dag(key, &dag, &root_ids, SESSION_DAG_BYTES);
                }
                (dag, root_ids)
            };
        if root_ids.is_empty() {
            return Ok(());
        }

        let queue_trie = QueueTrie::new(qbits, qlens).ok_or(PatternRunError::InvalidInput)?;
        self.probability_paths = OrderLanguage::path_count_exist(&dag, &root_ids);
        let use_compressed = self.probability_engine == 1
            || (self.probability_engine == 0 && self.probability_paths >= 100_000);
        let mut covered = vec![0u64; queue_trie.words];
        if use_compressed {
            let (language, ids) =
                OrderLanguage::build_separate_exist(&dag, &root_ids, self.probability_node_budget);
            self.probability_language_nodes = language.children.len() as u32;
            let mut projection = RootCoverage::new(&queue_trie, language, req, use_hold);
            let mut root_covered = vec![0u64; queue_trie.words];
            for (root, id) in root_ids.into_iter().zip(ids) {
                if !projection.cover(&dag, root, id, &mut root_covered) {
                    self.probability_fallback = true;
                    #[cfg(any(test, feature = "research"))]
                    {
                        self.pattern_stats.language_exceeded_roots += 1;
                    }
                }
                for (dst, src) in covered.iter_mut().zip(&root_covered) {
                    *dst |= src;
                }
            }
        } else {
            let mut orders = FastSet::default();
            for root in root_ids {
                collect_exist_dag_orders(&dag, root, 0, 0, &mut orders);
            }
            let mut scratch = QueueTrieScratch::new(queue_trie.node_count());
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
        }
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

    fn cache_probability_dag(
        &mut self,
        key: ProbabilityKey,
        dag: &Arc<ExistDag>,
        roots: &[u32],
        budget: usize,
    ) {
        let bytes = dag.nodes.len() * size_of::<FlatDagNode>()
            + dag.edges.len() * size_of::<ExistEdge>()
            + dag.productive.len()
            + (roots.len() + key.1.len()) * 4
            + 128;
        if bytes > budget {
            self.clear_probability_session();
        } else if self.probability_dags.len() >= 64 || self.probability_dag_bytes + bytes > budget {
            return;
        }
        self.probability_dag_bytes += bytes;
        self.probability_dags.insert(
            key,
            ProbabilityGeometry {
                dag: Arc::clone(dag),
                roots: roots.to_vec(),
            },
        );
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
        let (language, ids) =
            OrderLanguage::build_separate_exist(&dag, &root_ids, self.probability_node_budget);
        let mut projection = RootCoverage::new(&trie, language, req, use_hold);
        let mut covered = vec![0u64; trie.words];
        let mut output = Vec::with_capacity(root_ids.len());
        for ((root, counts), id) in root_ids.into_iter().zip(root_counts).zip(ids) {
            let _compressed = projection.cover(&dag, root, id, &mut covered);
            #[cfg(any(test, feature = "research"))]
            if !_compressed {
                self.pattern_stats.language_exceeded_roots += 1;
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

#[test]
fn oversized_session_retains_only_the_active_graph() {
    let mut solver = PcSolver::new(2);
    solver.probability_session_depth = 1;
    let board = full_board(2) ^ 15 ^ (15 << 10);
    let mut out = [0];
    solver
        .can_pc_pattern_many_packed(board, &[0], &[2], false, &mut out)
        .unwrap();
    assert_eq!(out, [1]);
    let previous = Arc::downgrade(&solver.probability_dags.values().next().unwrap().dag);
    let queue = [crate::queue_codec::encode_queue_ascii("OO").unwrap()];
    let roots = PcSolver::pattern_multiset_roots(&queue, &[2], 2, false);
    let (dag, ids, _) = solver.build_existence_dag(board, &roots).unwrap();
    let dag = Arc::new(dag);
    let active = Arc::downgrade(&dag);
    let key = (board, roots.into_iter().collect());
    let budget = solver.probability_dag_bytes - 1;
    solver.cache_probability_dag(key, &dag, &ids, budget);
    drop(dag);
    assert!(previous.upgrade().is_none());
    assert_eq!(solver.probability_dags.len(), 1);
    assert!(solver.probability_dag_bytes > budget);
    solver
        .can_pc_pattern_many_packed(board, &queue, &[2], false, &mut out)
        .unwrap();
    assert_eq!(out, [1]);
    assert_eq!(solver.probability_dag_hits, 1);
    solver.clear_probability_session();
    assert_eq!(solver.probability_dag_bytes, 0);
    assert!(active.upgrade().is_none());
}

#[test]
fn only_the_over_budget_root_uses_exact_coverage() {
    let mut solver = PcSolver::new(2);
    let board = full_board(2) ^ 15 ^ (15 << 10);
    let bits = ["II", "OO", "II", "IO"].map(|q| crate::queue_codec::encode_queue_ascii(q).unwrap());
    let lengths = [2; 4];
    solver.probability_engine = 1;
    let saves = solver
        .save_outcomes_pattern_packed(board, &bits, &lengths, false)
        .unwrap();
    assert_eq!(saves.len(), 2);
    // Two reserved IDs plus the suffix and root for exactly one of II or OO.
    solver.probability_node_budget = 4;
    let mut out = [0; 4];
    solver
        .can_pc_pattern_many_packed(board, &bits, &lengths, false, &mut out)
        .unwrap();
    assert_eq!(out, [1, 1, 1, 0]);
    assert!(solver.probability_fallback);
    assert_eq!(solver.probability_language_nodes, 4);
    assert_eq!(solver.pattern_stats.language_exceeded_roots, 1);
    assert_eq!(
        solver
            .save_outcomes_pattern_packed(board, &bits, &lengths, false)
            .unwrap(),
        saves
    );
    assert_eq!(solver.pattern_stats.language_exceeded_roots, 1);
}
