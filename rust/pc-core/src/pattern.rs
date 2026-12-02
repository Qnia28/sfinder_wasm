use super::*;

// Compatibility-mode pattern enumeration separates geometry from queue order.
// `remaining_counts` packs seven 4-bit piece counters (I,J,L,O,S,T,Z).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
struct MultisetState {
    board: u64,
    remaining_counts: u32,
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
        let mut layer_cache: FastMap<u64, PlacementSet> = FastMap::default();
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
                            edges.push(DagEdge::new(
                                TERMINAL_NODE,
                                piece,
                                pl.orientation,
                                pl.x,
                                pl.y,
                                7,
                                pl.raw_board,
                                self.height,
                            ));
                        }
                        continue;
                    }
                    let set = self.placement_set(st.board, piece);
                    for &pl in set.placements.iter() {
                        if pl.board == full {
                            edges.push(DagEdge::new(
                                TERMINAL_NODE,
                                piece,
                                pl.orientation,
                                pl.x,
                                pl.y,
                                7,
                                pl.raw_board,
                                self.height,
                            ));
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
                let set = if remaining == 2 {
                    self.placement_set_layer_only(st.board, piece, &mut layer_cache)
                } else {
                    self.placement_set_with_layer(st.board, piece, &mut layer_cache)
                };
                let expected_cells = (remaining - 1) as u32 * 4;
                for &pl in set.placements.iter() {
                    if pl.board == full {
                        continue;
                    }
                    let remaining_cells = total_cells - pl.board.count_ones();
                    if remaining_cells != expected_cells {
                        continue;
                    }
                    if let Some(lp) = last_piece {
                        if !piece_fits_last_4(pl.board, lp, self.height)
                            || self.stage9_can_finish_exact(pl.board, lp) == Some(false)
                        {
                            continue;
                        }
                    } else if remaining == 3 && !self.stage8_allows_counts(pl.board, next_counts) {
                        continue;
                    } else if !self.prune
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

    fn ensure_exist_state(
        st: MultisetState,
        state_ids: &mut FastMap<MultisetState, u32>,
        states: &mut Vec<MultisetState>,
        nodes: &mut Vec<FlatDagNode>,
    ) -> u32 {
        if let Some(&id) = state_ids.get(&st) {
            return id;
        }
        let id = EXIST_STATIC_NODE_COUNT + states.len() as u32;
        state_ids.insert(st, id);
        states.push(st);
        nodes.push(FlatDagNode::default());
        id
    }

    // Compact existence-only order DAG for Chance and Saves. Uses 8-byte
    // deduplicated edges and resolves Stage 8 directly via LGB2 pair masks into
    // 77 static terminal nodes, eliminating Stage-8/9 expansion and BFS.
    fn build_existence_dag(
        &mut self,
        start_board: u64,
        roots: &FastSet<u32>,
    ) -> (ExistDag, Vec<u32>, Vec<u32>) {
        let mut state_ids = FastMap::default();
        let mut states = Vec::new();
        let (mut nodes, mut edges) = ExistDag::init_static_nodes();
        let mut root_ids = Vec::with_capacity(roots.len());
        for &remaining_counts in roots {
            root_ids.push(Self::ensure_exist_state(
                MultisetState {
                    board: start_board,
                    remaining_counts,
                },
                &mut state_ids,
                &mut states,
                &mut nodes,
            ));
        }

        let mut cursor = 0usize;
        let mut cur_remaining = 0u8;
        let mut layer_cache: FastMap<u64, PlacementSet> = FastMap::default();
        let mut stage7_pair_cache: FastMap<u64, [u8; 7]> = FastMap::default();
        let can_cache_stage7 = self.height == 4 && self.stage8_oracle_entries() > 0;
        let full = full_board(self.height);
        let total_cells = self.height as u32 * 10;

        while cursor < states.len() {
            let node_id = EXIST_STATIC_NODE_COUNT as usize + cursor;
            let st = states[cursor];
            self.nodes += 1;
            let remaining = Self::multiset_total(st.remaining_counts);
            if remaining != cur_remaining {
                layer_cache.clear();
                if cur_remaining == 3 {
                    stage7_pair_cache.clear();
                }
                cur_remaining = remaining;
            }
            let edge_start = edges.len();

            if remaining == 1 {
                let p_idx = (st.remaining_counts.trailing_zeros() >> 2) as usize;
                let piece = Piece::ALL[p_idx];
                let ok = if let Some(can) = self.stage9_can_finish_exact(st.board, piece) {
                    can
                } else if let Some(opt_pl) = self.finish_placement_direct(st.board, piece) {
                    opt_pl.is_some_and(|pl| pl.board == full)
                } else {
                    let set = self.placement_set(st.board, piece);
                    set.placements.iter().any(|pl| pl.board == full)
                };
                if ok {
                    edges.push(ExistEdge {
                        next: TERMINAL_NODE,
                        piece,
                    });
                }
            } else if remaining == 2
                && let Some(&masks) = self.stage8_pair_masks_exact(st.board)
            {
                let a = (st.remaining_counts.trailing_zeros() >> 2) as usize;
                let rest = st.remaining_counts - (1u32 << (a * 4));
                let b = (rest.trailing_zeros() >> 2) as usize;
                if (masks[a] & (1u8 << b)) != 0 {
                    edges.push(ExistEdge {
                        next: exist_leaf_single(b),
                        piece: Piece::ALL[a],
                    });
                }
                if a != b && (masks[b] & (1u8 << a)) != 0 {
                    edges.push(ExistEdge {
                        next: exist_leaf_single(a),
                        piece: Piece::ALL[b],
                    });
                }
            } else if remaining == 2 {
                // Direct Stage-8 resolution when no LGB2 pair mask applies (5..=6L
                // or no legal pack): test final-piece finish inline without
                // creating Stage-9 DAG nodes or polluting the persistent cache.
                for piece in Piece::ALL {
                    if Self::multiset_count(st.remaining_counts, piece) == 0 {
                        continue;
                    }
                    let next_counts = Self::multiset_dec(st.remaining_counts, piece);
                    let lp_idx = (next_counts.trailing_zeros() >> 2) as usize;
                    let lp = Piece::ALL[lp_idx];
                    let set = self.placement_set_layer_only(st.board, piece, &mut layer_cache);
                    for &pl in set.placements.iter() {
                        if pl.board == full || total_cells - pl.board.count_ones() != 4 {
                            continue;
                        }
                        if !piece_fits_last_4(pl.board, lp, self.height) {
                            continue;
                        }
                        if let Some(can) = self.stage9_can_finish_exact(pl.board, lp) {
                            if can {
                                edges.push(ExistEdge {
                                    next: exist_leaf_single(lp_idx),
                                    piece,
                                });
                                break;
                            }
                            continue;
                        }
                        if self
                            .finish_placement_direct(pl.board, lp)
                            .flatten()
                            .is_some_and(|f| f.board == full)
                        {
                            edges.push(ExistEdge {
                                next: exist_leaf_single(lp_idx),
                                piece,
                            });
                            break;
                        }
                    }
                }
            } else if remaining == 3 {
                for piece in Piece::ALL {
                    if Self::multiset_count(st.remaining_counts, piece) == 0 {
                        continue;
                    }
                    let next_counts = Self::multiset_dec(st.remaining_counts, piece);
                    let a = (next_counts.trailing_zeros() >> 2) as usize;
                    let rest = next_counts - (1u32 << (a * 4));
                    let b = (rest.trailing_zeros() >> 2) as usize;

                    if can_cache_stage7 {
                        let key = Self::cache_key(st.board, piece);
                        let union_masks = if let Some(&cached) = stage7_pair_cache.get(&key) {
                            cached
                        } else {
                            let set =
                                self.placement_set_with_layer(st.board, piece, &mut layer_cache);
                            let mut u = [0u8; 7];
                            let mut all_resolved = true;
                            for &pl in set.placements.iter() {
                                if pl.board == full || total_cells - pl.board.count_ones() != 8 {
                                    continue;
                                }
                                if let Some(masks) = self.stage8_pair_masks_exact(pl.board) {
                                    for k in 0..7 {
                                        u[k] |= masks[k];
                                    }
                                } else {
                                    all_resolved = false;
                                    break;
                                }
                            }
                            if all_resolved {
                                stage7_pair_cache.insert(key, u);
                                u
                            } else {
                                // Unresolved Stage-8 board (e.g. non-standard table): fall through below.
                                let piece_edge_start = edges.len();
                                let mut allow_ab = false;
                                let mut allow_ba = false;
                                for &pl in set.placements.iter() {
                                    if pl.board == full || total_cells - pl.board.count_ones() != 8
                                    {
                                        continue;
                                    }
                                    if let Some(masks) = self.stage8_pair_masks_exact(pl.board) {
                                        allow_ab |= (masks[a] & (1u8 << b)) != 0;
                                        if a != b {
                                            allow_ba |= (masks[b] & (1u8 << a)) != 0;
                                        }
                                        if allow_ab && (a == b || allow_ba) {
                                            break;
                                        }
                                        continue;
                                    }
                                    let child = Self::ensure_exist_state(
                                        MultisetState {
                                            board: pl.board,
                                            remaining_counts: next_counts,
                                        },
                                        &mut state_ids,
                                        &mut states,
                                        &mut nodes,
                                    );
                                    if !edges[piece_edge_start..].iter().any(|e| e.next == child) {
                                        edges.push(ExistEdge { next: child, piece });
                                    }
                                }
                                if allow_ab && (a == b || allow_ba) {
                                    edges.truncate(piece_edge_start);
                                    let target = if a == b {
                                        exist_leaf_pair_ordered(a, a)
                                    } else {
                                        exist_leaf_pair_both(a, b)
                                    };
                                    edges.push(ExistEdge {
                                        next: target,
                                        piece,
                                    });
                                } else if allow_ab {
                                    edges.push(ExistEdge {
                                        next: exist_leaf_pair_ordered(a, b),
                                        piece,
                                    });
                                } else if allow_ba {
                                    edges.push(ExistEdge {
                                        next: exist_leaf_pair_ordered(b, a),
                                        piece,
                                    });
                                }
                                continue;
                            }
                        };
                        let allow_ab = (union_masks[a] & (1u8 << b)) != 0;
                        let allow_ba = a != b && (union_masks[b] & (1u8 << a)) != 0;
                        if allow_ab && (a == b || allow_ba) {
                            let target = if a == b {
                                exist_leaf_pair_ordered(a, a)
                            } else {
                                exist_leaf_pair_both(a, b)
                            };
                            edges.push(ExistEdge {
                                next: target,
                                piece,
                            });
                        } else if allow_ab {
                            edges.push(ExistEdge {
                                next: exist_leaf_pair_ordered(a, b),
                                piece,
                            });
                        } else if allow_ba {
                            edges.push(ExistEdge {
                                next: exist_leaf_pair_ordered(b, a),
                                piece,
                            });
                        }
                        continue;
                    }

                    let set = self.placement_set_with_layer(st.board, piece, &mut layer_cache);
                    let piece_edge_start = edges.len();
                    let mut allow_ab = false;
                    let mut allow_ba = false;
                    for &pl in set.placements.iter() {
                        if pl.board == full || total_cells - pl.board.count_ones() != 8 {
                            continue;
                        }
                        if let Some(masks) = self.stage8_pair_masks_exact(pl.board) {
                            allow_ab |= (masks[a] & (1u8 << b)) != 0;
                            if a != b {
                                allow_ba |= (masks[b] & (1u8 << a)) != 0;
                            }
                            if allow_ab && (a == b || allow_ba) {
                                break;
                            }
                            continue;
                        }
                        if !self.prune
                            && self.height > 4
                            && column_run_reject(pl.board, self.height)
                        {
                            continue;
                        }
                        let child = Self::ensure_exist_state(
                            MultisetState {
                                board: pl.board,
                                remaining_counts: next_counts,
                            },
                            &mut state_ids,
                            &mut states,
                            &mut nodes,
                        );
                        if !edges[piece_edge_start..].iter().any(|e| e.next == child) {
                            edges.push(ExistEdge { next: child, piece });
                        }
                    }
                    if allow_ab && (a == b || allow_ba) {
                        edges.truncate(piece_edge_start);
                        let target = if a == b {
                            exist_leaf_pair_ordered(a, a)
                        } else {
                            exist_leaf_pair_both(a, b)
                        };
                        edges.push(ExistEdge {
                            next: target,
                            piece,
                        });
                    } else if allow_ab {
                        edges.push(ExistEdge {
                            next: exist_leaf_pair_ordered(a, b),
                            piece,
                        });
                    } else if allow_ba {
                        edges.push(ExistEdge {
                            next: exist_leaf_pair_ordered(b, a),
                            piece,
                        });
                    }
                }
            } else {
                let expected_cells = (remaining - 1) as u32 * 4;
                for piece in Piece::ALL {
                    if Self::multiset_count(st.remaining_counts, piece) == 0 {
                        continue;
                    }
                    let next_counts = Self::multiset_dec(st.remaining_counts, piece);
                    let set = self.placement_set_with_layer(st.board, piece, &mut layer_cache);
                    let piece_edge_start = edges.len();
                    for &pl in set.placements.iter() {
                        if pl.board == full {
                            continue;
                        }
                        if total_cells - pl.board.count_ones() != expected_cells {
                            continue;
                        }
                        if !self.prune
                            && self.height > 4
                            && column_run_reject(pl.board, self.height)
                        {
                            continue;
                        }
                        let child = Self::ensure_exist_state(
                            MultisetState {
                                board: pl.board,
                                remaining_counts: next_counts,
                            },
                            &mut state_ids,
                            &mut states,
                            &mut nodes,
                        );
                        if !edges[piece_edge_start..].iter().any(|e| e.next == child) {
                            edges.push(ExistEdge { next: child, piece });
                        }
                    }
                }
            }

            nodes[node_id] = FlatDagNode {
                edge_start: edge_start as u32,
                edge_len: (edges.len() - edge_start) as u32,
            };
            cursor += 1;
        }

        let mut productive = vec![0u8; nodes.len()];
        productive[..EXIST_STATIC_NODE_COUNT as usize].fill(2);
        let mut dag = ExistDag {
            productive,
            nodes,
            edges,
        };
        for &root in &root_ids {
            exist_dag_productive(&mut dag, root);
        }
        root_ids.retain(|&root| dag.productive[root as usize] == 2);
        let root_counts = root_ids
            .iter()
            .map(|&root| states[(root - EXIST_STATIC_NODE_COUNT) as usize].remaining_counts)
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
                let (dag, root_ids, _) = self.build_existence_dag(start_board, &roots);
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
            return true;
        }

        let Some(queue_trie) = QueueTrie::new(qbits, qlens) else {
            return false;
        };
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
        let (dag, root_ids, root_counts) = self.build_existence_dag(start_board, &roots);
        if root_ids.is_empty() {
            return Some(Vec::new());
        }
        let trie = QueueTrie::new(qbits, qlens)?;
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

        let mut compact: FastMap<CompactSolution, Vec<u64>> = FastMap::default();
        let root_path_counts =
            crate::order_language::OrderLanguage::path_counts_for_roots(&dag, &root_ids);
        for (root, path_count) in root_ids.into_iter().zip(root_path_counts) {
            let reconstruction = collect_flat_dag_paths_with_memo(
                self.height,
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
        if compact.is_empty() {
            return Some(Vec::new());
        }

        let queue_trie = QueueTrie::new(qbits, qlens)?;
        let mut queue_scratch = QueueTrieScratch::new(queue_trie.node_count());

        // Deduplicate per-solution order lists and map every order to its dense
        // ID once so the coverage accumulation loop performs zero hash lookups.
        let mut order_to_id: FastMap<u64, u32> = FastMap::default();
        let mut unique_orders: Vec<u64> = Vec::new();
        let mut sol_order_ids: Vec<(CompactSolution, Vec<u32>)> = Vec::with_capacity(compact.len());
        for (solution, mut orders) in compact {
            if orders.len() > 1 {
                orders.sort_unstable();
                orders.dedup();
            }
            let mut ids = Vec::with_capacity(orders.len());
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
                ids.push(id);
            }
            sol_order_ids.push((solution, ids));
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
        let mut out = Vec::with_capacity(sol_order_ids.len());

        for (solution, order_ids) in sol_order_ids {
            let mut min_lo = u32::MAX;
            let mut max_hi = 0u32;
            let mut total_span = 0usize;
            for &oid in &order_ids {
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
            let range_len = (max_hi - min_lo) as usize;
            let mut cases = if total_span <= 256 || total_span.saturating_mul(2) <= range_len {
                touched_dfs.clear();
                for &oid in &order_ids {
                    let (start, len) = order_intervals[oid as usize];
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
                for &oid in &order_ids {
                    let (start, len) = order_intervals[oid as usize];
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
                    order_count: order_ids.len().min(u32::MAX as usize) as u32,
                },
                cases,
            });
        }
        out.sort_by_key(|entry| entry.solution.masks);
        Some(out)
    }
}
