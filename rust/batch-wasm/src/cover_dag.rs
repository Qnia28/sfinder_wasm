use pc_core::{FastSet, Physics};
use std::rc::Rc;

use crate::clear_map::{
    ClearInfo, advance_cleared, advance_cleared_fast, clear_info_table, floor_mask,
    map_original_mask, mapped_masks, normalize_base,
};
use crate::common::{
    BatchOperation, BatchVariant, BatchWorkspace, MAX_OPERATIONS, locked_next_board,
};
use crate::mode::{Mode, annotate_variant_tspins};
use crate::queue_cache::QueuePrefixCache;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
struct TerminalKey {
    order: u64,
    ids: u64,
    clears: u64,
    depth: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
struct StructuralKey {
    prefix: u64,
    board: u64,
    remaining: u16,
    cleared_rows: u8,
    mode_state: u8,
}

#[derive(Clone, Copy, Default)]
struct StructuralEdge {
    id: u8,
    next: usize,
    clear_lines: u8,
    spin: u8,
    pc_after: bool,
}

struct StructuralNode {
    frontier: u32,
    terminal: bool,
    mode_state: u8,
    edge_start: usize,
    edge_len: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
struct VariantSeenKey {
    ids: u64,
    board: u64,
    order: u64,
    clears: u64,
    remaining: u16,
    cleared_rows: u8,
    depth: u8,
}

struct VariantSearch<'a> {
    operations: &'a [BatchOperation],
    height: u8,
    physics: Physics,
    mode: Mode,
    seen: FastSet<VariantSeenKey>,
    terminal: FastSet<TerminalKey>,
    variants: Vec<BatchVariant>,
}

#[derive(Clone, Copy)]
struct VariantSearchState {
    board: u64,
    cleared_rows: u8,
    remaining: u16,
    depth: u8,
    order: u64,
    ids: u64,
    clears: u64,
    tspins: u32,
    pc_mask: u16,
}

impl VariantSearch<'_> {
    fn recurse(&mut self, st: VariantSearchState) {
        if st.remaining == 0 {
            let key = TerminalKey {
                order: st.order,
                ids: st.ids,
                clears: st.clears,
                depth: st.depth,
            };
            if self.terminal.insert(key)
                && self.mode.variant_accepts(
                    self.operations,
                    st.ids,
                    st.clears,
                    st.tspins,
                    st.pc_mask,
                    st.depth,
                )
            {
                self.variants.push(BatchVariant {
                    ids: st.ids,
                    clears: st.clears,
                    tspins: st.tspins,
                    pc_mask: st.pc_mask,
                });
            }
            return;
        }

        let seen_key = VariantSeenKey {
            ids: st.ids,
            board: st.board,
            order: st.order,
            clears: st.clears,
            remaining: st.remaining,
            cleared_rows: st.cleared_rows,
            depth: st.depth,
        };
        if !self.seen.insert(seen_key) {
            return;
        }

        let mut remaining = st.remaining;
        while remaining != 0 {
            let id = remaining.trailing_zeros() as usize;
            remaining &= remaining - 1;
            let op = self.operations[id];
            let cells = map_original_mask(op.mask, st.cleared_rows, self.height);
            if cells == 0 {
                continue;
            }
            let Some(next_board) =
                locked_next_board(st.board, op.piece, cells, self.height, self.physics)
            else {
                continue;
            };
            let next_cleared = advance_cleared(st.board, cells, st.cleared_rows, self.height);
            let new_lines = next_cleared.count_ones() - st.cleared_rows.count_ones();
            let cleared_count = next_cleared.count_ones();
            let pc_after = next_board == floor_mask(cleared_count);
            let spin = self.mode.spin_kind(
                st.board,
                op.piece,
                cells,
                self.height,
                self.physics,
                new_lines > 0,
            );

            let shift3 = st.depth as u32 * 3;
            let shift4 = st.depth as u32 * 4;
            let shift2 = st.depth as u32 * 2;
            self.recurse(VariantSearchState {
                board: next_board,
                cleared_rows: next_cleared,
                remaining: st.remaining & !(1 << id),
                depth: st.depth + 1,
                order: st.order | ((op.piece as u64) << shift3),
                ids: st.ids | ((id as u64) << shift4),
                clears: st.clears | ((new_lines as u64) << shift3),
                tspins: st.tspins | ((spin as u32) << shift2),
                pc_mask: st.pc_mask | ((pc_after as u16) << st.depth),
            });
        }
    }
}

pub(crate) fn run_variant_engine(
    ws: &mut BatchWorkspace,
    base: u64,
    height: u8,
    physics: Physics,
    mode: Mode,
) -> bool {
    let (board, cleared_rows) = normalize_base(base, height);
    let count = ws.operations.len();
    let mut search = VariantSearch {
        operations: &ws.operations,
        height,
        physics,
        mode,
        seen: FastSet::default(),
        terminal: FastSet::default(),
        variants: Vec::new(),
    };
    search.recurse(VariantSearchState {
        board,
        cleared_rows,
        remaining: if count == 0 { 0 } else { (1u16 << count) - 1 },
        depth: 0,
        order: 0,
        ids: 0,
        clears: 0,
        tspins: 0,
        pc_mask: 0,
    });
    ws.variants = search.variants;
    if !mode.needs_spin() {
        for variant in &mut ws.variants {
            annotate_variant_tspins(variant, &ws.operations, base, height, physics);
        }
    }
    ws.covered.clear();
    true
}

struct DagBuilder<'a> {
    compressed: bool,
    frontier_budget: usize,
    exhausted: bool,
    queue_filter: Option<QueuePrefixCache>,
    operations: &'a [BatchOperation],
    maps: &'a [[u64; 64]],
    clear_infos: &'a [ClearInfo; 64],
    height: u8,
    physics: Physics,
    mode: Mode,
    index: pc_core::FastMap<StructuralKey, usize>,
    nodes: Vec<StructuralNode>,
    edges: Vec<StructuralEdge>,
}

impl DagBuilder<'_> {
    fn build(&mut self, key: StructuralKey) -> usize {
        if let Some(&id) = self.index.get(&key) {
            return id;
        }
        let id = self.nodes.len();
        self.index.insert(key, id);
        self.nodes.push(StructuralNode {
            frontier: if self.compressed {
                key.prefix as u32
            } else {
                0
            },
            terminal: key.remaining == 0,
            mode_state: key.mode_state,
            edge_start: 0,
            edge_len: 0,
        });
        if key.remaining == 0 {
            return id;
        }

        let mut edges = [StructuralEdge::default(); MAX_OPERATIONS];
        let mut edge_len = 0;
        let mut remaining = key.remaining;
        while remaining != 0 {
            let op_id = remaining.trailing_zeros() as usize;
            remaining &= remaining - 1;
            let op = self.operations[op_id];
            let depth = self.operations.len() - key.remaining.count_ones() as usize;
            let next_prefix = if let Some(filter) = &mut self.queue_filter {
                if self.compressed {
                    let Some(frontier) =
                        filter.advance(key.prefix as u32, op.piece, self.frontier_budget)
                    else {
                        self.exhausted = true;
                        return id;
                    };
                    if frontier == u32::MAX {
                        crate::diagnostics::add(16, 1);
                        continue;
                    }
                    frontier as u64
                } else {
                    let prefix = key.prefix | ((op.piece as u64) << (depth * 3));
                    if !filter.any(prefix, depth as u8 + 1) {
                        crate::diagnostics::add(16, 1);
                        continue;
                    }
                    prefix
                }
            } else {
                0
            };
            let cells = self.maps[op_id][key.cleared_rows as usize];
            if cells == 0 {
                continue;
            }
            let Some(next_board) =
                locked_next_board(key.board, op.piece, cells, self.height, self.physics)
            else {
                continue;
            };
            let next_cleared = advance_cleared_fast(
                key.board,
                cells,
                key.cleared_rows,
                self.height,
                self.clear_infos,
            );
            let new_lines = (next_cleared.count_ones() - key.cleared_rows.count_ones()) as u8;
            let cleared_count = next_cleared.count_ones();
            let pc_after = next_board == floor_mask(cleared_count);
            let spin = self.mode.spin_kind(
                key.board,
                op.piece,
                cells,
                self.height,
                self.physics,
                new_lines > 0,
            );
            let Some(next_mode_state) =
                self.mode
                    .step(key.mode_state, op.piece, new_lines, spin, pc_after)
            else {
                continue;
            };
            let next = self.build(StructuralKey {
                prefix: next_prefix,
                board: next_board,
                remaining: key.remaining & !(1 << op_id),
                cleared_rows: next_cleared,
                mode_state: next_mode_state,
            });
            if self.exhausted {
                return id;
            }
            if !self.nodes[next].terminal && self.nodes[next].edge_len == 0 {
                continue;
            }
            edges[edge_len] = StructuralEdge {
                id: op_id as u8,
                next,
                clear_lines: new_lines,
                spin,
                pc_after,
            };
            edge_len += 1;
        }
        self.nodes[id].edge_start = self.edges.len();
        self.nodes[id].edge_len = edge_len;
        self.edges.extend_from_slice(&edges[..edge_len]);
        id
    }
}

#[derive(Clone, Copy)]
struct PathState {
    depth: u8,
    order: u64,
    ids: u64,
    clears: u64,
    tspins: u32,
    pc_mask: u16,
    queue_live: bool,
}

struct PathCollector<'a> {
    compressed: bool,
    product_seen: FastSet<(usize, u8, u8)>,
    coverage_only: bool,
    operations: &'a [BatchOperation],
    nodes: &'a [StructuralNode],
    edges: &'a [StructuralEdge],
    mode: Mode,
    terminal: FastSet<TerminalKey>,
    variants: Vec<BatchVariant>,
    queue_cache: QueuePrefixCache,
    covered_bits: Vec<u64>,
    prefix_prune: bool,
}

impl PathCollector<'_> {
    fn recurse(&mut self, node_id: usize, st: PathState, last_piece: u8, last_clear: u8) {
        if self.coverage_only && !self.product_seen.insert((node_id, last_piece, last_clear)) {
            return;
        }
        let node = &self.nodes[node_id];
        if node.terminal {
            if !self
                .mode
                .terminal_accepts(node.mode_state, last_piece, last_clear)
            {
                return;
            }
            if st.queue_live && !self.covered_bits.is_empty() {
                let bits: Rc<[u64]> = if self.compressed {
                    self.queue_cache
                        .trie
                        .coverage_for_frontier(&self.queue_cache.frontiers[node.frontier as usize])
                        .into()
                } else {
                    self.queue_cache.viable(st.order, st.depth)
                };
                for (dst, src) in self.covered_bits.iter_mut().zip(bits.iter()) {
                    *dst |= src;
                }
            }
            if self.coverage_only {
                return;
            }
            let key = TerminalKey {
                order: st.order,
                ids: st.ids,
                clears: st.clears,
                depth: st.depth,
            };
            if self.terminal.insert(key) {
                self.variants.push(BatchVariant {
                    ids: st.ids,
                    clears: st.clears,
                    tspins: st.tspins,
                    pc_mask: st.pc_mask,
                });
            }
            return;
        }

        for edge in &self.edges[node.edge_start..node.edge_start + node.edge_len] {
            let op = self.operations[edge.id as usize];
            let shift3 = st.depth as u32 * 3;
            let shift4 = st.depth as u32 * 4;
            let shift2 = st.depth as u32 * 2;
            let next_order = st.order | ((op.piece as u64) << shift3);
            let mut queue_live = st.queue_live;
            if self.prefix_prune && queue_live {
                let bits = self.queue_cache.viable(next_order, st.depth + 1);
                queue_live = bits.iter().any(|&x| x != 0);
                if !queue_live {
                    crate::diagnostics::add(16, 1);
                }
            }
            self.recurse(
                edge.next,
                PathState {
                    depth: st.depth + 1,
                    order: next_order,
                    ids: st.ids | ((edge.id as u64) << shift4),
                    clears: st.clears | ((edge.clear_lines as u64) << shift3),
                    tspins: st.tspins | ((edge.spin as u32) << shift2),
                    pc_mask: st.pc_mask | ((edge.pc_after as u16) << st.depth),
                    queue_live,
                },
                op.piece as u8,
                edge.clear_lines,
            );
        }
    }
}

pub(crate) fn run_engine(
    coverage_only: bool,
    ws: &mut BatchWorkspace,
    base: u64,
    height: u32,
    physics: Physics,
    mode: u32,
    use_hold: bool,
) -> bool {
    #[cfg(feature = "research")]
    {
        ws.research.frontier_fallback = false;
    }
    if !(2..=6).contains(&height) || ws.operations.len() > MAX_OPERATIONS {
        return false;
    }
    let Some(mode) = Mode::from_code(mode) else {
        return false;
    };
    run_engine_projection(
        coverage_only,
        coverage_only,
        ws,
        base,
        height as u8,
        physics,
        mode,
        use_hold,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_engine_projection(
    coverage_only: bool,
    compressed: bool,
    ws: &mut BatchWorkspace,
    base: u64,
    height: u8,
    physics: Physics,
    mode: Mode,
    use_hold: bool,
) -> bool {
    if ws.queues.is_empty() {
        if coverage_only {
            ws.covered.clear();
            ws.variants.clear();
            return true;
        }
        return run_variant_engine(ws, base, height, physics, mode);
    }
    let (board, cleared_rows) = normalize_base(base, height);
    let maps = mapped_masks(&ws.operations, height);
    let infos = clear_info_table(height);
    let count = ws.operations.len();
    let cached = ws.prepared.take(&ws.queues, use_hold);
    let mut queue_cache =
        Some(cached.unwrap_or_else(|| QueuePrefixCache::new(&ws.queues, use_hold)));
    #[cfg(feature = "research")]
    let frontier_budget = ws.research.frontier_budget.unwrap_or(200_000);
    #[cfg(not(feature = "research"))]
    let frontier_budget = 200_000;
    let mut builder = DagBuilder {
        compressed,
        frontier_budget,
        exhausted: false,
        queue_filter: if coverage_only {
            queue_cache.take()
        } else {
            None
        },
        operations: &ws.operations,
        maps: &maps,
        clear_infos: &infos,
        height,
        physics,
        mode,
        index: pc_core::FastMap::default(),
        nodes: Vec::new(),
        edges: Vec::new(),
    };
    let root = builder.build(StructuralKey {
        prefix: 0,
        board,
        remaining: if count == 0 { 0 } else { (1u16 << count) - 1 },
        cleared_rows,
        mode_state: 0,
    });
    if builder.exhausted {
        drop(builder);
        // Discard the incomplete graph and retry the exact prefix engine.
        #[cfg(feature = "research")]
        {
            ws.research.frontier_fallback = true;
        }
        crate::diagnostics::add(11, 1);
        return run_engine_projection(
            coverage_only,
            false,
            ws,
            base,
            height,
            physics,
            mode,
            use_hold,
        );
    }
    crate::diagnostics::add(8, builder.nodes.len() as u64);
    crate::diagnostics::add(9, builder.edges.len() as u64);
    let covered_words = ws.queues.len().div_ceil(64);
    let mut collector = PathCollector {
        compressed,
        product_seen: FastSet::default(),
        coverage_only,
        operations: &ws.operations,
        nodes: &builder.nodes,
        edges: &builder.edges,
        mode,
        terminal: FastSet::default(),
        variants: Vec::new(),
        queue_cache: builder
            .queue_filter
            .take()
            .unwrap_or_else(|| queue_cache.take().expect("queue projector")),
        covered_bits: vec![0u64; covered_words],
        prefix_prune: !coverage_only && ws.queues.len() <= 512,
    };
    collector.recurse(
        root,
        PathState {
            depth: 0,
            order: 0,
            ids: 0,
            clears: 0,
            tspins: 0,
            pc_mask: 0,
            queue_live: !ws.queues.is_empty(),
        },
        7,
        0,
    );
    ws.variants = collector.variants;
    if !mode.needs_spin() {
        for variant in &mut ws.variants {
            annotate_variant_tspins(variant, &ws.operations, base, height, physics);
        }
    }

    ws.covered.clear();
    ws.covered.resize(ws.queues.len(), 0);
    for qi in 0..ws.queues.len() {
        if collector
            .covered_bits
            .get(qi >> 6)
            .is_some_and(|word| word & (1u64 << (qi & 63)) != 0)
        {
            ws.covered[collector.queue_cache.trie.perm[qi] as usize] = 1;
        }
    }
    if crate::common::in_session() {
        ws.prepared.store(&ws.queues, collector.queue_cache);
    }
    true
}
