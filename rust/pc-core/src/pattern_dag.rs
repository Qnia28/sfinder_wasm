use super::*;
#[path = "pattern_compact.rs"]
mod compact;
#[path = "pattern_layer.rs"]
mod layer;
use layer::{Layer, LayerIndex, Stage7, pair};
#[cfg(test)]
#[path = "pattern_dag_tests.rs"]
mod tests;

#[inline]
fn push_dag<T>(items: &mut Vec<T>, item: T, limit: usize) {
    if items.len() == items.capacity() {
        grow_dag(items, limit);
    }
    items.push(item);
}

#[cold]
#[inline(never)]
fn grow_dag<T>(items: &mut Vec<T>, limit: usize) {
    // Doubling past the DAG limit reserves space the builder can never use.
    let len = items.len();
    let capacity = (len * 2).max(4).min(limit);
    items.reserve_exact(capacity - len);
}

struct Builder<E> {
    nodes: Vec<FlatDagNode>,
    edges: Vec<E>,
    max_nodes: usize,
    max_edges: usize,
    next: Layer,
    index: LayerIndex,
    #[cfg(any(test, feature = "research"))]
    peak_edges: usize,
}

#[derive(Default)]
struct Expansion {
    allowed: u32,
    last: u32,
    sets: [Option<PlacementSet>; 7],
    // Per piece, (next board index, placement index) in first-encounter order.
    moves: [Vec<(u32, usize)>; 7],
    stage7: Stage7,
}

trait PatternEdge: Copy {
    const EXISTENCE: bool;
    fn placement(next: u32, pl: Placement, height: u8) -> Self;
    fn tail<const CHECK: bool>(
        build: &mut Builder<Self>,
        solver: &mut PcSolver,
        expansion: &mut Expansion,
        board: u64,
        counts: u32,
        remaining: u8,
    ) -> Option<()>;
}

impl PcSolver {
    // One nibble per piece, indexed by the number of placements left.
    // With Hold, move d (zero-based) can use anything in positions 0..=d+1.
    // The last position need not exist: a queue can end with a held piece.
    pub(super) fn layer_pieces(qbits: &[u64], qlens: &[u8], req: u8, hold: bool) -> Vec<u32> {
        let mut allowed = vec![0; req as usize + 1];
        let mut previous = u64::MAX;
        let mut previous_len = 0;
        for (&bits, &len) in qbits.iter().zip(qlens) {
            if len < req {
                continue;
            }
            let shared = ((bits ^ previous).trailing_zeros() / 3) as u8;
            let take = len.min(req + u8::from(hold));
            for i in shared.min(previous_len)..take {
                let piece = (bits >> (3 * i)) & 7;
                allowed[(req - i) as usize] |= 0xf << (4 * piece);
            }
            previous = bits;
            previous_len = take;
        }
        if hold {
            let mut seen = allowed[req as usize];
            for rem in (1..=req as usize).rev() {
                seen |= allowed[rem - 1];
                allowed[rem] = seen;
            }
        }
        allowed
    }

    pub(crate) fn build_multiset_dag(
        &mut self,
        start_board: u64,
        roots: &FastSet<u32>,
        allowed: &[u32],
    ) -> Option<(FlatDag, Vec<u32>, Vec<u32>)> {
        let mut dag = FlatDag::default();
        let mut entries =
            self.build_layers(start_board, roots, &mut dag.nodes, &mut dag.edges, allowed)?;
        dag.productive.resize(dag.nodes.len(), 0);
        entries.retain(|&(root, _)| flat_dag_productive(&mut dag, root));
        let (mut ids, counts): (Vec<_>, _) = entries.into_iter().unzip();
        dag.compact(&mut ids);
        #[cfg(any(test, feature = "research"))]
        {
            self.pattern_stats.nodes_compacted = dag.nodes.len();
            self.pattern_stats.edges_compacted = dag.edges.len();
        }
        Some((dag, ids, counts))
    }

    pub(crate) fn build_existence_dag(
        &mut self,
        start_board: u64,
        roots: &FastSet<u32>,
    ) -> Option<(ExistDag, Vec<u32>, Vec<u32>)> {
        let (mut nodes, mut edges) = ExistDag::init_static_nodes();
        let mut entries = self.build_layers(start_board, roots, &mut nodes, &mut edges, &[])?;
        let mut productive = vec![0; nodes.len()];
        productive[..EXIST_STATIC_NODE_COUNT as usize].fill(2);
        let mut dag = ExistDag {
            nodes,
            edges,
            productive,
        };
        entries.retain(|&(root, _)| exist_dag_productive(&mut dag, root));
        let (mut ids, counts): (Vec<_>, _) = entries.into_iter().unzip();
        dag.compact(&mut ids);
        #[cfg(any(test, feature = "research"))]
        {
            self.pattern_stats.nodes_compacted = dag.nodes.len();
            self.pattern_stats.edges_compacted = dag.edges.len();
        }
        Some((dag, ids, counts))
    }

    fn build_layers<E: PatternEdge>(
        &mut self,
        start_board: u64,
        roots: &FastSet<u32>,
        nodes: &mut Vec<FlatDagNode>,
        edges: &mut Vec<E>,
        allowed: &[u32],
    ) -> Option<Vec<(u32, u32)>> {
        let (max_nodes, max_edges) = self.pattern_dag_limits();
        #[cfg(any(test, feature = "research"))]
        let max_nodes = if E::EXISTENCE {
            max_nodes.min(crate::dag::EXIST_TERMINAL_SLOT as usize)
        } else {
            max_nodes
        };
        #[cfg(any(test, feature = "research"))]
        {
            self.pattern_stats = PatternStats {
                builds: self.pattern_stats.builds + 1,
                edges_built: edges.len(),
                ..Default::default()
            };
        }
        if nodes.len() + roots.len() > max_nodes || edges.len() > max_edges {
            return None;
        }
        let mut cur = Layer {
            boards: vec![start_board],
            offsets: vec![0, roots.len() as u32],
            states: Vec::with_capacity(roots.len()),
            stage7: Vec::new(),
        };
        let mut entries = Vec::with_capacity(roots.len());
        for &counts in roots {
            let id = nodes.len() as u32;
            nodes.push(FlatDagNode::default());
            cur.states.push((counts, id));
            entries.push((id, counts));
        }
        let mut build = Builder {
            #[cfg(any(test, feature = "research"))]
            peak_edges: edges.len(),
            nodes: std::mem::take(nodes),
            edges: std::mem::take(edges),
            max_nodes,
            max_edges,
            next: Layer::default(),
            index: LayerIndex::default(),
        };
        let mut expansion = Expansion::default();
        while let Some(&(counts, _)) = cur.states.first() {
            let remaining = Self::multiset_total(counts);
            if !E::EXISTENCE {
                expansion.allowed = allowed[remaining as usize];
                expansion.last = allowed[1];
            }
            build.index.begin(&mut build.next, build.nodes.len());
            self.nodes += cur.states.len() as u64;
            for (bi, &board) in cur.boards.iter().enumerate() {
                let states = &cur.states[cur.offsets[bi] as usize..cur.offsets[bi + 1] as usize];
                if states.is_empty() {
                    continue;
                }
                #[cfg(any(test, feature = "research"))]
                {
                    self.pattern_stats.layers[remaining as usize].boards += 1;
                }
                expansion.sets = Default::default();
                let max_new = if remaining >= 4 {
                    build.prepare(self, &mut expansion, board, states, remaining)
                } else {
                    if remaining == 3 && E::EXISTENCE {
                        expansion.stage7 = cur
                            .stage7
                            .get_mut(bi)
                            .map(std::mem::take)
                            .unwrap_or_default();
                    }
                    // At most four orientations per cell and one shared leaf per piece.
                    remaining as usize * (4 * 10 * MAX_HEIGHT as usize + 1)
                };
                for &(counts, id) in states {
                    let start = build.edges.len();
                    let ok = if max_new <= max_edges - start
                        && max_new <= max_nodes - build.nodes.len()
                    {
                        build.expand::<false>(self, &mut expansion, board, counts, remaining)
                    } else {
                        build.expand::<true>(self, &mut expansion, board, counts, remaining)
                    };
                    #[cfg(any(test, feature = "research"))]
                    {
                        let stats = &mut self.pattern_stats;
                        stats.peak_nodes = stats.peak_nodes.max(build.nodes.len());
                        stats.peak_edges = build.peak_edges;
                        if ok.is_none() {
                            stats.nodes_built = build.nodes.len();
                            stats.edges_built = build.edges.len();
                        }
                    }
                    ok?;
                    build.nodes[id as usize] = FlatDagNode {
                        edge_start: start as u32,
                        edge_len: (build.edges.len() - start) as u32,
                    };
                }
            }
            #[cfg(any(test, feature = "research"))]
            {
                let stats = &mut self.pattern_stats;
                stats.layer(
                    remaining,
                    cur.states.len(),
                    build.nodes.len(),
                    build.edges.len(),
                );
                stats.layers[remaining as usize].candidates = cur.boards.len();
                if remaining == 4 {
                    stats.stage7_boards = build.next.stage7.len();
                    stats.layers[3].candidates = stats.stage7_boards;
                }
            }
            if remaining == 4 && !E::EXISTENCE {
                build.next.stage7 = Vec::new();
            }
            cur.stage7 = Vec::new();
            build.index.group(&mut build.next);
            std::mem::swap(&mut cur, &mut build.next);
        }
        *nodes = build.nodes;
        *edges = build.edges;
        Some(entries)
    }
}

impl<E: PatternEdge> Builder<E> {
    fn prepare(
        &mut self,
        solver: &mut PcSolver,
        expansion: &mut Expansion,
        board: u64,
        states: &[(u32, u32)],
        remaining: u8,
    ) -> usize {
        // OR preserves nonzero nibbles even when the counts themselves differ.
        let mut present = states.iter().fold(0, |mask, &(counts, _)| mask | counts);
        if !E::EXISTENCE {
            present &= expansion.allowed;
        }
        let occupied = solver.height as u32 * 10 - u32::from(remaining - 1) * 4;
        let mut bound = 0;
        for piece in Piece::ALL {
            if PcSolver::multiset_count(present, piece) == 0 {
                continue;
            }
            let moves = &mut expansion.moves[piece as usize];
            moves.clear();
            let set = solver.placement_set(board, piece);
            for (i, pl) in set.placements.iter().enumerate() {
                if pl.board.count_ones() != occupied {
                    continue;
                }
                if E::EXISTENCE
                    && moves
                        .iter()
                        .any(|&(_, j)| set.placements[j].board == pl.board)
                {
                    continue;
                }
                let bi = self.index.board(&mut self.next, pl.board, remaining == 4);
                moves.push((bi, i));
            }
            bound += moves.len();
            expansion.sets[piece as usize] = Some(set);
        }
        bound
    }

    #[inline]
    fn expand<const CHECK: bool>(
        &mut self,
        solver: &mut PcSolver,
        expansion: &mut Expansion,
        board: u64,
        counts: u32,
        remaining: u8,
    ) -> Option<()> {
        if remaining <= 3 {
            return E::tail::<CHECK>(self, solver, expansion, board, counts, remaining);
        }
        let playable = if E::EXISTENCE {
            counts
        } else {
            counts & expansion.allowed
        };
        for piece in Piece::ALL {
            if PcSolver::multiset_count(playable, piece) == 0 {
                continue;
            }
            let next_counts = PcSolver::multiset_dec(counts, piece);
            let set = expansion.sets[piece as usize].as_ref().unwrap();
            for &(bi, i) in &expansion.moves[piece as usize] {
                let pl = set.placements[i];
                if remaining == 4
                    && !self.next.stage7[bi as usize].allows(solver, pl.board, next_counts)
                {
                    #[cfg(any(test, feature = "research"))]
                    {
                        solver.pattern_stats.stage7_pruned += 1;
                    }
                    continue;
                }
                let child = self.child::<CHECK>(bi, next_counts)?;
                self.push::<CHECK>(E::placement(child, pl, solver.height))?;
            }
        }
        Some(())
    }

    #[inline]
    fn child<const CHECK: bool>(&mut self, bi: u32, counts: u32) -> Option<u32> {
        self.index
            .child::<CHECK>(&mut self.next, &mut self.nodes, self.max_nodes, bi, counts)
    }

    #[inline]
    fn push<const CHECK: bool>(&mut self, edge: E) -> Option<()> {
        if CHECK && self.edges.len() >= self.max_edges {
            return None;
        }
        push_dag(&mut self.edges, edge, self.max_edges);
        #[cfg(any(test, feature = "research"))]
        {
            self.peak_edges = self.peak_edges.max(self.edges.len());
        }
        Some(())
    }
}

impl PatternEdge for DagEdge {
    const EXISTENCE: bool = false;

    fn placement(next: u32, pl: Placement, height: u8) -> Self {
        Self::new(
            next,
            pl.piece,
            pl.orientation,
            pl.x,
            pl.y,
            7,
            pl.raw_board,
            height,
        )
    }

    fn tail<const CHECK: bool>(
        build: &mut Builder<Self>,
        solver: &mut PcSolver,
        expansion: &mut Expansion,
        board: u64,
        counts: u32,
        remaining: u8,
    ) -> Option<()> {
        let full = full_board(solver.height);
        for piece in Piece::ALL {
            if PcSolver::multiset_count(counts & expansion.allowed, piece) == 0 {
                continue;
            }
            if remaining == 1 {
                if let Some(pl) = solver.finish_placement_direct(board, piece)
                    && pl.board == full
                {
                    build.push::<CHECK>(Self::placement(TERMINAL_NODE, pl, solver.height))?;
                }
                continue;
            }
            let rest = PcSolver::multiset_dec(counts, piece);
            let first = rest.trailing_zeros() >> 2;
            if remaining == 2
                && (rest & expansion.last == 0
                    || !solver.stage8_pair_allows(board, piece, 1 << first, 2))
            {
                continue;
            }
            let set =
                solver.placement_set_for_board(board, piece, &mut expansion.sets, remaining != 2);
            for &pl in set.placements.iter() {
                if solver.height as u32 * 10 - pl.board.count_ones() != u32::from(remaining - 1) * 4
                {
                    continue;
                }
                let next = match remaining {
                    2 => {
                        let last = Piece::ALL[first as usize];
                        if !piece_fits_last_4(pl.board, last, solver.height)
                            || !solver.can_finish_last_piece(pl.board, last)
                        {
                            continue;
                        }
                        terminal_last_piece_node(last)
                    }
                    _ => {
                        if !solver.stage8_allows_counts(pl.board, rest) {
                            continue;
                        }
                        let bi = build.index.board(&mut build.next, pl.board, false);
                        build.child::<CHECK>(bi, rest)?
                    }
                };
                build.push::<CHECK>(Self::placement(next, pl, solver.height))?;
            }
        }
        Some(())
    }
}

impl PatternEdge for ExistEdge {
    const EXISTENCE: bool = true;

    fn placement(next: u32, pl: Placement, _: u8) -> Self {
        Self::new(next, pl.piece)
    }

    fn tail<const CHECK: bool>(
        build: &mut Builder<Self>,
        solver: &mut PcSolver,
        expansion: &mut Expansion,
        board: u64,
        counts: u32,
        remaining: u8,
    ) -> Option<()> {
        if remaining == 1 {
            let piece = Piece::ALL[(counts.trailing_zeros() >> 2) as usize];
            if solver.can_finish_last_piece(board, piece) {
                build.push::<CHECK>(Self::new(TERMINAL_NODE, piece))?;
            }
            return Some(());
        }
        for piece in Piece::ALL {
            if PcSolver::multiset_count(counts, piece) == 0 {
                continue;
            }
            let rest = PcSolver::multiset_dec(counts, piece);
            if remaining == 2 {
                let last = (rest.trailing_zeros() >> 2) as usize;
                let allowed = if let Some(masks) = solver.stage8_pair_masks_exact(board) {
                    masks[piece as usize] & (1 << last) != 0
                } else {
                    let lp = Piece::ALL[last];
                    let set =
                        solver.placement_set_for_board(board, piece, &mut expansion.sets, false);
                    set.placements.iter().any(|pl| {
                        solver.height as u32 * 10 - pl.board.count_ones() == 4
                            && piece_fits_last_4(pl.board, lp, solver.height)
                            && solver.can_finish_last_piece(pl.board, lp)
                    })
                };
                if allowed {
                    build.push::<CHECK>(Self::new(exist_leaf_single(last), piece))?;
                }
                continue;
            }
            let (a, b) = pair(rest);
            let (ab, ba) = if let Some(masks) = expansion.stage7.masks(solver, board, piece) {
                (masks[a] & (1 << b) != 0, a != b && masks[b] & (1 << a) != 0)
            } else {
                let set = solver.placement_set_for_board(board, piece, &mut expansion.sets, true);
                build.partial_pairs::<CHECK>(solver, &set, piece, rest, (a, b))?
            };
            let leaf = match (ab, ba) {
                (true, true) => exist_leaf_pair_both(a, b),
                (true, false) => exist_leaf_pair_ordered(a, b),
                (false, true) => exist_leaf_pair_ordered(b, a),
                (false, false) => continue,
            };
            build.push::<CHECK>(Self::new(leaf, piece))?;
        }
        Some(())
    }
}

impl Builder<ExistEdge> {
    fn partial_pairs<const CHECK: bool>(
        &mut self,
        solver: &PcSolver,
        set: &PlacementSet,
        piece: Piece,
        rest: u32,
        (a, b): (usize, usize),
    ) -> Option<(bool, bool)> {
        let occupied = solver.height as u32 * 10 - 8;
        let mut ab = false;
        let mut ba = false;
        // Decide before appending: a later complete pair subsumes all unknown
        // children, which must never count against either construction limit.
        for pl in set.placements.iter() {
            if pl.board.count_ones() == occupied
                && let Some(masks) = solver.stage8_pair_masks_exact(pl.board)
            {
                ab |= masks[a] & (1 << b) != 0;
                ba |= a != b && masks[b] & (1 << a) != 0;
                if ab && (a == b || ba) {
                    return Some((ab, ba));
                }
            }
        }
        let start = self.edges.len();
        for pl in set.placements.iter() {
            if pl.board.count_ones() != occupied
                || solver.stage8_pair_masks_exact(pl.board).is_some()
            {
                continue;
            }
            let bi = self.index.board(&mut self.next, pl.board, false);
            let child = self.child::<CHECK>(bi, rest)?;
            if !self.edges[start..].iter().any(|edge| edge.next() == child) {
                self.push::<CHECK>(ExistEdge::new(child, piece))?;
            }
        }
        Some((ab, ba))
    }
}
