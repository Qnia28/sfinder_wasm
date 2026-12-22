//! Output-specific reconstruction. Queue state and original colouring remain
//! part of the key; piece-order identity is unnecessary for geometry/coverage.
use crate::board::board_mask;
use crate::dag::{
    CompactSolution, FlatDag, TERMINAL_NODE, is_terminal_node, map_placement_to_original,
    terminal_last_piece,
};
use crate::{FastMap, FastSet, Piece, QueueTrie, QueueTrieScratch};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
struct GeometryState {
    node: u32,
    cleared: u8,
    colour: CompactSolution,
    queue: u64,
    depth: u8,
}

#[derive(Default)]
pub(crate) struct GeometryStats {
    pub(crate) visits: u64,
    pub(crate) skipped: u64,
}

type GeometryCoverageRows = Vec<([u64; 7], u32)>;

trait Projection {
    type Output;
    fn advance(&mut self, state: u64, piece: Piece, depth: u8) -> Option<Option<u64>>;
    fn finish(&mut self, colour: CompactSolution, state: u64, out: &mut Self::Output);
}

struct GeometryOnly;
impl Projection for GeometryOnly {
    type Output = FastSet<CompactSolution>;
    fn advance(&mut self, state: u64, _: Piece, _: u8) -> Option<Option<u64>> {
        Some(Some(state))
    }
    fn finish(&mut self, colour: CompactSolution, _: u64, out: &mut Self::Output) {
        out.insert(colour);
    }
}

struct QueueProjection<'a> {
    trie: &'a QueueTrie,
    hold: bool,
    scratch: QueueTrieScratch,
    state_pool: Vec<u32>,
    state_ranges: Vec<(u32, u32)>,
    next_buf: Vec<u32>,
    ids: FastMap<u64, Vec<u32>>,
    transitions: Vec<[u32; 7]>,
    coverages: FastMap<u32, Vec<u64>>,
    state_entries: usize,
    state_budget: usize,
}

#[inline]
fn hash_u32_slice(slice: &[u32]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &x in slice {
        h ^= x as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

impl Projection for QueueProjection<'_> {
    type Output = FastMap<CompactSolution, Vec<u64>>;
    fn advance(&mut self, state: u64, piece: Piece, _: u8) -> Option<Option<u64>> {
        let cached = self.transitions[state as usize][piece as usize];
        if cached != u32::MAX {
            return Some((cached != 0).then_some(cached as u64));
        }
        let (r_start, r_end) = self.state_ranges[state as usize];
        self.next_buf.clear();
        self.trie.advance_frontier_into(
            &self.state_pool[r_start as usize..r_end as usize],
            piece as u8,
            self.hold,
            &mut self.scratch,
            &mut self.next_buf,
        );
        self.next_buf.sort_unstable();
        let id = if self.next_buf.is_empty() {
            0
        } else {
            let h = hash_u32_slice(&self.next_buf);
            let mut found = None;
            if let Some(bucket) = self.ids.get(&h) {
                for &cand_id in bucket {
                    let (cs, ce) = self.state_ranges[cand_id as usize];
                    if &self.state_pool[cs as usize..ce as usize] == self.next_buf.as_slice() {
                        found = Some(cand_id);
                        break;
                    }
                }
            }
            if let Some(id) = found {
                id
            } else {
                // Budget exhaustion discards this attempt and uses full exact enumeration.
                if self.state_ranges.len() >= self.state_budget
                    || self.state_entries + self.next_buf.len() > 1_000_000
                {
                    return None;
                }
                self.state_entries += self.next_buf.len();
                let id = self.state_ranges.len() as u32;
                let start = self.state_pool.len() as u32;
                self.state_pool.extend_from_slice(&self.next_buf);
                let end = self.state_pool.len() as u32;
                self.state_ranges.push((start, end));
                self.ids.entry(h).or_default().push(id);
                self.transitions.push([u32::MAX; 7]);
                id
            }
        };
        self.transitions[state as usize][piece as usize] = id;
        Some((id != 0).then_some(id as u64))
    }
    fn finish(&mut self, colour: CompactSolution, state: u64, out: &mut Self::Output) {
        if (self.coverages.len() + 1).saturating_mul(self.trie.words) > 8_388_608 {
            self.coverages.clear();
        }
        let coverage = self.coverages.entry(state as u32).or_insert_with(|| {
            let mut bits = vec![0; self.trie.words];
            let (s, e) = self.state_ranges[state as usize];
            for &queue in &self.state_pool[s as usize..e as usize] {
                self.trie.add_state_coverage(queue, &mut bits);
            }
            bits
        });
        let target = out
            .entry(colour)
            .or_insert_with(|| vec![0; self.trie.words]);
        for (target, &bits) in target.iter_mut().zip(coverage.iter()) {
            *target |= bits;
        }
    }
}

// Small DAGs are cheaper to project at leaves. Cache an order's bitmap globally,
// without retaining per-geometry order sets or accumulating per-case quality.
struct LeafProjection<'a> {
    trie: &'a QueueTrie,
    hold: bool,
    depth: u8,
    scratch: QueueTrieScratch,
    coverages: FastMap<u64, Vec<u64>>,
}
impl Projection for LeafProjection<'_> {
    type Output = FastMap<CompactSolution, Vec<u64>>;
    fn advance(&mut self, state: u64, piece: Piece, depth: u8) -> Option<Option<u64>> {
        Some(Some(state | ((piece as u64 + 1) << (depth as u32 * 3))))
    }
    fn finish(&mut self, colour: CompactSolution, state: u64, out: &mut Self::Output) {
        // Eviction only recomputes exact coverage; it never truncates results.
        if (self.coverages.len() + 1).saturating_mul(self.trie.words) > 8_388_608 {
            self.coverages.clear();
        }
        let coverage = self.coverages.entry(state).or_insert_with(|| {
            self.trie
                .coverage_for_order(state, self.depth, self.hold, &mut self.scratch)
        });
        if coverage.iter().all(|&word| word == 0) {
            return;
        }
        let target = out
            .entry(colour)
            .or_insert_with(|| vec![0; self.trie.words]);
        for (target, &bits) in target.iter_mut().zip(coverage.iter()) {
            *target |= bits;
        }
    }
}

struct Walk<'a, P: Projection> {
    height: u8,
    initial_board: u64,
    full_orig: u64,
    dag: &'a FlatDag,
    projection: P,
    seen: FastSet<GeometryState>,
    memo_enabled: bool,
    stats: GeometryStats,
    out: P::Output,
}

impl<P: Projection> Walk<'_, P> {
    fn visit(&mut self, state: GeometryState) -> Option<()> {
        self.stats.visits += 1;
        if self.memo_enabled {
            if self.seen.contains(&state) {
                self.stats.skipped += 1;
                return Some(());
            }
            if self.seen.len() < 200_000 {
                self.seen.insert(state);
            }
        }
        let meta = self.dag.nodes[state.node as usize];
        for index in meta.edge_start..meta.edge_start + meta.edge_len {
            let edge = self.dag.edges[index as usize];
            if !is_terminal_node(edge.next) && self.dag.productive[edge.next as usize] != 2 {
                continue;
            }
            let piece = edge.piece();
            let Some(queue) = self.projection.advance(state.queue, piece, state.depth)? else {
                continue;
            };
            let Some((cleared, mask)) = map_placement_to_original(
                self.height,
                state.cleared,
                piece,
                edge.orientation(),
                edge.x(),
                edge.y(),
                edge.raw_full_rows(),
            ) else {
                continue;
            };
            let colour = state.colour.with_piece_mask(piece, mask);
            if edge.next == TERMINAL_NODE {
                self.projection.finish(colour, queue, &mut self.out);
            } else if let Some(lp) = terminal_last_piece(edge.next) {
                if let Some(final_queue) = self.projection.advance(queue, lp, state.depth + 1)? {
                    let last_mask = self.full_orig & !(self.initial_board | colour.occupied());
                    debug_assert_eq!(last_mask.count_ones(), 4);
                    let final_colour = colour.with_piece_mask(lp, last_mask);
                    self.projection
                        .finish(final_colour, final_queue, &mut self.out);
                }
            } else {
                self.visit(GeometryState {
                    node: edge.next,
                    cleared,
                    colour,
                    queue,
                    depth: state.depth + 1,
                })?;
            }
        }
        Some(())
    }
}

pub(crate) fn collect_geometry(
    height: u8,
    initial_board: u64,
    dag: &FlatDag,
    root: u32,
    cleared: u8,
) -> (FastSet<CompactSolution>, GeometryStats) {
    let memo_enabled = crate::order_language::OrderLanguage::path_count(dag, &[root]) >= 100_000;
    let full_orig = board_mask(height);
    let mut walk = Walk {
        height,
        initial_board: initial_board & full_orig,
        full_orig,
        dag,
        projection: GeometryOnly,
        seen: FastSet::default(),
        memo_enabled,
        stats: GeometryStats::default(),
        out: FastSet::default(),
    };
    walk.visit(GeometryState {
        node: root,
        cleared,
        colour: CompactSolution::default(),
        queue: 0,
        depth: 0,
    });
    (walk.out, walk.stats)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn collect_path_geometry(
    height: u8,
    initial_board: u64,
    dag: &FlatDag,
    roots: &[u32],
    cleared: u8,
    trie: &QueueTrie,
    hold: bool,
    required: u8,
    state_budget: usize,
) -> Option<(GeometryCoverageRows, GeometryStats)> {
    let full_orig = board_mask(height);
    let init_masked = initial_board & full_orig;
    let path_count = crate::order_language::OrderLanguage::path_count(dag, roots);
    // Budgets below the default intentionally bypass LeafProjection so callers can
    // bound or exercise QueueProjection fallback; budgets at or above default keep it.
    if path_count < 100_000 && state_budget >= crate::DEFAULT_GEOMETRY_STATE_BUDGET {
        // At most one cached bitmap per leaf order, bounded by this path budget.
        let mut walk = Walk {
            height,
            initial_board: init_masked,
            full_orig,
            dag,
            projection: LeafProjection {
                trie,
                hold,
                depth: required,
                scratch: QueueTrieScratch::new(trie.node_count()),
                coverages: FastMap::default(),
            },
            seen: FastSet::default(),
            memo_enabled: false,
            stats: GeometryStats::default(),
            out: FastMap::default(),
        };
        for &root in roots {
            if dag.productive[root as usize] == 2 {
                walk.visit(GeometryState {
                    node: root,
                    cleared,
                    colour: CompactSolution::default(),
                    queue: 0,
                    depth: 0,
                })?;
            }
        }
        return Some((coverage_rows(height, walk.out), walk.stats));
    }
    let initial_state = trie.initial_state();
    let init_hash = hash_u32_slice(&[initial_state]);
    let projection = QueueProjection {
        trie,
        hold,
        scratch: QueueTrieScratch::new(trie.node_count()),
        state_pool: vec![initial_state],
        state_ranges: vec![(0, 0), (0, 1)],
        next_buf: Vec::with_capacity(64),
        ids: FastMap::from_iter([(init_hash, vec![1])]),
        transitions: vec![[0; 7], [u32::MAX; 7]],
        coverages: FastMap::default(),
        state_entries: 1,
        state_budget,
    };
    let memo_enabled = path_count >= 100_000;
    let mut walk = Walk {
        height,
        initial_board: init_masked,
        full_orig,
        dag,
        projection,
        seen: FastSet::default(),
        memo_enabled,
        stats: GeometryStats::default(),
        out: FastMap::default(),
    };
    for &root in roots {
        if dag.productive[root as usize] == 2 {
            walk.visit(GeometryState {
                node: root,
                cleared,
                colour: CompactSolution::default(),
                queue: 1,
                depth: 0,
            })?;
        }
    }
    Some((coverage_rows(height, walk.out), walk.stats))
}

fn coverage_rows(height: u8, out: FastMap<CompactSolution, Vec<u64>>) -> GeometryCoverageRows {
    let mut rows: Vec<_> = out
        .into_iter()
        .filter_map(|(colour, coverage)| {
            let count = coverage.iter().map(|word| word.count_ones()).sum::<u32>();
            (count != 0).then(|| (colour.masks(height), count))
        })
        .collect();
    rows.sort_unstable_by_key(|row| row.0);
    rows
}
