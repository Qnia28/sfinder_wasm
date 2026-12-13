use super::*;
use crate::dag::EXIST_STATIC_EDGE_COUNT;

#[inline]
fn check_edge_limit(len: usize, max_edges: usize) -> Option<()> {
    (len < max_edges).then_some(())
}

impl PcSolver {
    pub(crate) fn build_multiset_dag(
        &mut self,
        start_board: u64,
        roots: &FastSet<u32>,
    ) -> Option<(FlatDag, Vec<u32>, Vec<u32>)> {
        let (max_nodes, max_edges) = self.pattern_dag_limits();
        if roots.len() > max_nodes {
            return None;
        }
        let mut nodes = Vec::with_capacity(roots.len());
        let mut edges = Vec::new();
        let mut cur_layer: Vec<LayerNode> = Vec::with_capacity(roots.len());
        let mut next_layer: Vec<LayerNode> = Vec::new();
        let mut next_table = LayerStateTable::new();
        let mut root_entries: Vec<(u32, u32)> = Vec::with_capacity(roots.len());
        for &remaining_counts in roots {
            let id = nodes.len() as u32;
            nodes.push(FlatDagNode::default());
            cur_layer.push(LayerNode {
                board: start_board,
                remaining_counts,
                node_id: id,
            });
            root_entries.push((id, remaining_counts));
        }

        // Layer-by-layer BFS sorted by `board`: identical boards are adjacent,
        // replacing the layer-wide placement HashMap with a 7-slot stack array
        // and reusing one compact 4-byte-slot LayerStateTable across layers.
        let full = full_board(self.height);
        let total_cells = self.height as u32 * 10;

        while !cur_layer.is_empty() {
            if cur_layer.len() > 1 {
                cur_layer.sort_unstable_by_key(|item| item.board);
            }
            let remaining = Self::multiset_total(cur_layer[0].remaining_counts);
            next_layer.clear();
            if remaining > 2 {
                next_table.clear();
            }
            let mut prev_board = u64::MAX;
            let mut board_sets: [Option<PlacementSet>; 7] = Default::default();

            for &item in &cur_layer {
                debug_assert_eq!(Self::multiset_total(item.remaining_counts), remaining);
                self.nodes += 1;
                if item.board != prev_board {
                    prev_board = item.board;
                    board_sets = Default::default();
                }
                let edge_start = edges.len();
                for piece in Piece::ALL {
                    if Self::multiset_count(item.remaining_counts, piece) == 0 {
                        continue;
                    }
                    let next_counts = Self::multiset_dec(item.remaining_counts, piece);
                    if remaining == 1 {
                        if let Some(opt_pl) = self.finish_placement_direct(item.board, piece) {
                            if let Some(pl) = opt_pl
                                && pl.board == full
                            {
                                check_edge_limit(edges.len(), max_edges)?;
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
                        let set = self.placement_set_for_board(
                            item.board,
                            piece,
                            &mut board_sets,
                            true,
                        );
                        for &pl in set.placements.iter() {
                            if pl.board == full {
                                check_edge_limit(edges.len(), max_edges)?;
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
                    if remaining == 2 {
                        let next_idx = (next_counts.trailing_zeros() >> 2) as u8;
                        let next_mask = 1u8 << next_idx;
                        if !self.stage8_pair_allows(item.board, piece, next_mask, 2) {
                            continue;
                        }
                        let lp = Piece::ALL[next_idx as usize];
                        let set = self.placement_set_for_board(
                            item.board,
                            piece,
                            &mut board_sets,
                            false,
                        );
                        for &pl in set.placements.iter() {
                            if pl.board == full || total_cells - pl.board.count_ones() != 4 {
                                continue;
                            }
                            if !piece_fits_last_4(pl.board, lp, self.height) {
                                continue;
                            }
                            if self.can_finish_last_piece(pl.board, lp) {
                                // 2-step terminal leaf: skip creating Stage-9 DAG nodes; the
                                // final piece uniquely fills the remaining 4 empty original cells.
                                check_edge_limit(edges.len(), max_edges)?;
                                edges.push(DagEdge::new(
                                    terminal_last_piece_node(lp),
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
                    let set =
                        self.placement_set_for_board(item.board, piece, &mut board_sets, true);
                    let expected_cells = (remaining - 1) as u32 * 4;
                    for &pl in set.placements.iter() {
                        if pl.board == full {
                            continue;
                        }
                        let remaining_cells = total_cells - pl.board.count_ones();
                        if remaining_cells != expected_cells {
                            continue;
                        }
                        if remaining == 3 && !self.stage8_allows_counts(pl.board, next_counts) {
                            continue;
                        }
                        let child = next_table.get_or_insert(
                            pl.board,
                            next_counts,
                            &mut next_layer,
                            &mut nodes,
                            max_nodes,
                        )?;
                        check_edge_limit(edges.len(), max_edges)?;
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
                nodes[item.node_id as usize] = FlatDagNode {
                    edge_start: edge_start as u32,
                    edge_len: (edges.len() - edge_start) as u32,
                };
            }
            drop(board_sets);
            std::mem::swap(&mut cur_layer, &mut next_layer);
        }
        drop(cur_layer);
        drop(next_layer);
        drop(next_table);

        let mut dag = FlatDag {
            productive: vec![0u8; nodes.len()],
            nodes,
            edges,
        };
        for &(root, _) in &root_entries {
            flat_dag_productive(&mut dag, root);
        }
        let mut root_ids = Vec::with_capacity(root_entries.len());
        let mut root_counts = Vec::with_capacity(root_entries.len());
        for (root, counts) in root_entries {
            if dag.productive[root as usize] == 2 {
                root_ids.push(root);
                root_counts.push(counts);
            }
        }
        Some((dag, root_ids, root_counts))
    }

    // Compact existence-only order DAG for Chance and Saves. Uses 8-byte
    // deduplicated edges, board-sorted layers with stack-allocated per-board
    // caches, and resolves Stage 8 directly into 77 static terminal nodes.
    pub(crate) fn build_existence_dag(
        &mut self,
        start_board: u64,
        roots: &FastSet<u32>,
    ) -> Option<(ExistDag, Vec<u32>, Vec<u32>)> {
        let (max_nodes, max_edges) = self.pattern_dag_limits();
        if EXIST_STATIC_NODE_COUNT as usize + roots.len() > max_nodes
            || EXIST_STATIC_EDGE_COUNT > max_edges
        {
            return None;
        }
        let (mut nodes, mut edges) = ExistDag::init_static_nodes();
        let mut cur_layer: Vec<LayerNode> = Vec::with_capacity(roots.len());
        let mut next_layer: Vec<LayerNode> = Vec::new();
        let mut next_table = LayerStateTable::new();
        let mut root_entries: Vec<(u32, u32)> = Vec::with_capacity(roots.len());
        for &remaining_counts in roots {
            let id = nodes.len() as u32;
            nodes.push(FlatDagNode::default());
            cur_layer.push(LayerNode {
                board: start_board,
                remaining_counts,
                node_id: id,
            });
            root_entries.push((id, remaining_counts));
        }

        let can_cache_stage7 = self.height == 4 && self.stage8_oracle_entries() > 0;
        let full = full_board(self.height);
        let total_cells = self.height as u32 * 10;

        while !cur_layer.is_empty() {
            if cur_layer.len() > 1 {
                cur_layer.sort_unstable_by_key(|item| item.board);
            }
            let remaining = Self::multiset_total(cur_layer[0].remaining_counts);
            next_layer.clear();
            if remaining > 2 {
                next_table.clear();
            }
            let mut prev_board = u64::MAX;
            let mut board_sets: [Option<PlacementSet>; 7] = Default::default();
            let mut stage7_pairs: [Option<[u8; 7]>; 7] = Default::default();

            for &item in &cur_layer {
                debug_assert_eq!(Self::multiset_total(item.remaining_counts), remaining);
                self.nodes += 1;
                if item.board != prev_board {
                    prev_board = item.board;
                    board_sets = Default::default();
                    if remaining == 3 {
                        stage7_pairs = Default::default();
                    }
                }
                let edge_start = edges.len();

                if remaining == 1 {
                    let p_idx = (item.remaining_counts.trailing_zeros() >> 2) as usize;
                    let piece = Piece::ALL[p_idx];
                    if self.can_finish_last_piece(item.board, piece) {
                        check_edge_limit(edges.len(), max_edges)?;
                        edges.push(ExistEdge {
                            next: TERMINAL_NODE,
                            piece,
                        });
                    }
                } else if remaining == 2
                    && let Some(&masks) = self.stage8_pair_masks_exact(item.board)
                {
                    let a = (item.remaining_counts.trailing_zeros() >> 2) as usize;
                    let rest = item.remaining_counts - (1u32 << (a * 4));
                    let b = (rest.trailing_zeros() >> 2) as usize;
                    if (masks[a] & (1u8 << b)) != 0 {
                        check_edge_limit(edges.len(), max_edges)?;
                        edges.push(ExistEdge {
                            next: exist_leaf_single(b),
                            piece: Piece::ALL[a],
                        });
                    }
                    if a != b && (masks[b] & (1u8 << a)) != 0 {
                        check_edge_limit(edges.len(), max_edges)?;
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
                        if Self::multiset_count(item.remaining_counts, piece) == 0 {
                            continue;
                        }
                        let next_counts = Self::multiset_dec(item.remaining_counts, piece);
                        let lp_idx = (next_counts.trailing_zeros() >> 2) as usize;
                        let lp = Piece::ALL[lp_idx];
                        let set = self.placement_set_for_board(
                            item.board,
                            piece,
                            &mut board_sets,
                            false,
                        );
                        for &pl in set.placements.iter() {
                            if pl.board == full || total_cells - pl.board.count_ones() != 4 {
                                continue;
                            }
                            if !piece_fits_last_4(pl.board, lp, self.height) {
                                continue;
                            }
                            if self.can_finish_last_piece(pl.board, lp) {
                                check_edge_limit(edges.len(), max_edges)?;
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
                        if Self::multiset_count(item.remaining_counts, piece) == 0 {
                            continue;
                        }
                        let next_counts = Self::multiset_dec(item.remaining_counts, piece);
                        let a = (next_counts.trailing_zeros() >> 2) as usize;
                        let rest = next_counts - (1u32 << (a * 4));
                        let b = (rest.trailing_zeros() >> 2) as usize;

                        if can_cache_stage7 {
                            let union_masks = if let Some(cached) = stage7_pairs[piece as usize] {
                                cached
                            } else {
                                let set = self.placement_set_for_board(
                                    item.board,
                                    piece,
                                    &mut board_sets,
                                    true,
                                );
                                let mut u = [0u8; 7];
                                let mut all_resolved = true;
                                for &pl in set.placements.iter() {
                                    if pl.board == full
                                        || total_cells - pl.board.count_ones() != 8
                                    {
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
                                    stage7_pairs[piece as usize] = Some(u);
                                    u
                                } else {
                                    self.push_stage7_fallback_edges(
                                        &set,
                                        piece,
                                        (a, b),
                                        next_counts,
                                        full,
                                        total_cells,
                                        &mut next_table,
                                        &mut next_layer,
                                        &mut nodes,
                                        &mut edges,
                                    )?;
                                    continue;
                                }
                            };
                            let allow_ab = (union_masks[a] & (1u8 << b)) != 0;
                            let allow_ba = a != b && (union_masks[b] & (1u8 << a)) != 0;
                            push_exist_pair_leaf(
                                &mut edges, piece, a, b, allow_ab, allow_ba, max_edges,
                            )?;
                            continue;
                        }

                        let set =
                            self.placement_set_for_board(item.board, piece, &mut board_sets, true);
                        self.push_stage7_fallback_edges(
                            &set,
                            piece,
                            (a, b),
                            next_counts,
                            full,
                            total_cells,
                            &mut next_table,
                            &mut next_layer,
                            &mut nodes,
                            &mut edges,
                        )?;
                    }
                } else {
                    let expected_cells = (remaining - 1) as u32 * 4;
                    for piece in Piece::ALL {
                        if Self::multiset_count(item.remaining_counts, piece) == 0 {
                            continue;
                        }
                        let next_counts = Self::multiset_dec(item.remaining_counts, piece);
                        let set =
                            self.placement_set_for_board(item.board, piece, &mut board_sets, true);
                        let piece_edge_start = edges.len();
                        for &pl in set.placements.iter() {
                            if pl.board == full {
                                continue;
                            }
                            if total_cells - pl.board.count_ones() != expected_cells {
                                continue;
                            }
                            let child = next_table.get_or_insert(
                                pl.board,
                                next_counts,
                                &mut next_layer,
                                &mut nodes,
                                max_nodes,
                            )?;
                            if !edges[piece_edge_start..].iter().any(|e| e.next == child) {
                                check_edge_limit(edges.len(), max_edges)?;
                                edges.push(ExistEdge { next: child, piece });
                            }
                        }
                    }
                }

                nodes[item.node_id as usize] = FlatDagNode {
                    edge_start: edge_start as u32,
                    edge_len: (edges.len() - edge_start) as u32,
                };
            }
            drop(board_sets);
            std::mem::swap(&mut cur_layer, &mut next_layer);
        }
        drop(cur_layer);
        drop(next_layer);
        drop(next_table);

        let mut productive = vec![0u8; nodes.len()];
        productive[..EXIST_STATIC_NODE_COUNT as usize].fill(2);
        let mut dag = ExistDag {
            productive,
            nodes,
            edges,
        };
        for &(root, _) in &root_entries {
            exist_dag_productive(&mut dag, root);
        }
        let mut root_ids = Vec::with_capacity(root_entries.len());
        let mut root_counts = Vec::with_capacity(root_entries.len());
        for (root, counts) in root_entries {
            if dag.productive[root as usize] == 2 {
                root_ids.push(root);
                root_counts.push(counts);
            }
        }
        Some((dag, root_ids, root_counts))
    }

    // Stage-7 placements for `piece` when the Stage-8 pair masks are not all
    // known. Resolved placements fold into one pair leaf for the last pieces
    // `(a, b)`; the rest become child nodes. A leaf allowing every order
    // replaces this piece's child edges.
    #[allow(clippy::too_many_arguments)]
    fn push_stage7_fallback_edges(
        &self,
        set: &PlacementSet,
        piece: Piece,
        (a, b): (usize, usize),
        next_counts: u32,
        full: u64,
        total_cells: u32,
        next_table: &mut LayerStateTable,
        next_layer: &mut Vec<LayerNode>,
        nodes: &mut Vec<FlatDagNode>,
        edges: &mut Vec<ExistEdge>,
    ) -> Option<()> {
        let (max_nodes, max_edges) = self.pattern_dag_limits();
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
            let child =
                next_table.get_or_insert(pl.board, next_counts, next_layer, nodes, max_nodes)?;
            if !edges[piece_edge_start..].iter().any(|e| e.next == child) {
                check_edge_limit(edges.len(), max_edges)?;
                edges.push(ExistEdge { next: child, piece });
            }
        }
        if allow_ab && (a == b || allow_ba) {
            edges.truncate(piece_edge_start);
        }
        push_exist_pair_leaf(edges, piece, a, b, allow_ab, allow_ba, max_edges)
    }
}

#[inline]
fn push_exist_pair_leaf(
    edges: &mut Vec<ExistEdge>,
    piece: Piece,
    a: usize,
    b: usize,
    allow_ab: bool,
    allow_ba: bool,
    max_edges: usize,
) -> Option<()> {
    let next = if allow_ab && (a == b || allow_ba) {
        if a == b {
            exist_leaf_pair_ordered(a, a)
        } else {
            exist_leaf_pair_both(a, b)
        }
    } else if allow_ab {
        exist_leaf_pair_ordered(a, b)
    } else if allow_ba {
        exist_leaf_pair_ordered(b, a)
    } else {
        return Some(());
    };
    check_edge_limit(edges.len(), max_edges)?;
    edges.push(ExistEdge { next, piece });
    Some(())
}
