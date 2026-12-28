use crate::board::{FULL_ROW, MAX_HEIGHT, board_mask, row};
use crate::{CELLS, FastMap, FastSet, Piece};

#[inline]
pub(crate) fn full_row_mask(raw_board: u64, height: u8) -> u8 {
    let mut mask = 0u8;
    if height == 4 {
        if (raw_board & FULL_ROW) == FULL_ROW {
            mask |= 1;
        }
        if ((raw_board >> 10) & FULL_ROW) == FULL_ROW {
            mask |= 2;
        }
        if ((raw_board >> 20) & FULL_ROW) == FULL_ROW {
            mask |= 4;
        }
        if ((raw_board >> 30) & FULL_ROW) == FULL_ROW {
            mask |= 8;
        }
    } else {
        for ny in 0..height {
            if row(raw_board, ny) == FULL_ROW {
                mask |= 1 << ny;
            }
        }
    }
    mask
}

// Compact 8-byte geometry DAG edge (down from 24 bytes).
// `packed` encodes piece(3), orientation(2), x(4), y(3), saved(3), raw_full_rows(6).
#[derive(Clone, Copy, Debug)]
pub(crate) struct DagEdge {
    pub(crate) next: u32,
    packed: u32,
}

impl DagEdge {
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        next: u32,
        piece: Piece,
        orientation: u8,
        x: i8,
        y: i8,
        saved: u8,
        raw_board: u64,
        height: u8,
    ) -> Self {
        debug_assert!((0..10).contains(&x) && (0..6).contains(&y) && orientation < 4 && saved <= 7);
        let full_rows = full_row_mask(raw_board, height) as u32;
        let packed = (piece as u32)
            | ((orientation as u32) << 3)
            | ((x as u32) << 5)
            | ((y as u32) << 9)
            | ((saved as u32) << 12)
            | (full_rows << 15);
        Self { next, packed }
    }

    #[inline]
    pub(crate) fn piece(self) -> Piece {
        Piece::ALL[(self.packed & 7) as usize]
    }
    #[inline]
    pub(crate) fn orientation(self) -> u8 {
        ((self.packed >> 3) & 3) as u8
    }
    #[inline]
    pub(crate) fn x(self) -> i8 {
        ((self.packed >> 5) & 15) as i8
    }
    #[inline]
    pub(crate) fn y(self) -> i8 {
        ((self.packed >> 9) & 7) as i8
    }
    #[inline]
    pub(crate) fn raw_full_rows(self) -> u8 {
        ((self.packed >> 15) & 63) as u8
    }
}

// Structural search and pattern-level compatibility search share one flat
// edge arena. This keeps allocation/cache behaviour consistent across every
// wrapper and avoids one Vec allocation per DAG node.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FlatDagNode {
    pub(crate) edge_start: u32,
    pub(crate) edge_len: u32,
}

#[derive(Debug, Default)]
pub(crate) struct FlatDag {
    pub(crate) nodes: Vec<FlatDagNode>,
    pub(crate) edges: Vec<DagEdge>,
    pub(crate) productive: Vec<u8>,
}
impl FlatDag {
    #[inline]
    pub(crate) fn edges(&self, node: u32) -> &[DagEdge] {
        let meta = self.nodes[node as usize];
        let start = meta.edge_start as usize;
        &self.edges[start..start + meta.edge_len as usize]
    }
}

pub(crate) const EXIST_TERMINAL_SLOT: u32 = (1 << 29) - 1;

#[repr(transparent)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct ExistEdge(u32);

impl ExistEdge {
    #[inline]
    pub(crate) fn new(next: u32, piece: Piece) -> Self {
        debug_assert!(next < EXIST_TERMINAL_SLOT || next == TERMINAL_NODE);
        let slot = if next == TERMINAL_NODE {
            EXIST_TERMINAL_SLOT
        } else {
            next
        };
        Self((slot << 3) | piece as u32)
    }

    #[inline]
    pub(crate) fn next(self) -> u32 {
        match self.0 >> 3 {
            EXIST_TERMINAL_SLOT => TERMINAL_NODE,
            id => id,
        }
    }

    #[inline]
    pub(crate) fn piece(self) -> Piece {
        Piece::ALL[(self.0 & 7) as usize]
    }
}

#[test]
fn existence_edge_preserves_slot_and_piece() {
    assert_eq!(size_of::<ExistEdge>(), 4);
    for piece in Piece::ALL {
        for id in [0, 35_999_999, EXIST_TERMINAL_SLOT - 1, TERMINAL_NODE] {
            let edge = ExistEdge::new(id, piece);
            assert_eq!((edge.next(), edge.piece()), (id, piece));
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct ExistDag {
    pub(crate) nodes: Vec<FlatDagNode>,
    pub(crate) edges: Vec<ExistEdge>,
    pub(crate) productive: Vec<u8>,
}

pub(crate) const EXIST_STATIC_NODE_COUNT: u32 = 77;
pub(crate) const EXIST_STATIC_EDGE_COUNT: usize = 98;
const SYM_PAIR_ROW: [u32; 6] = [0, 6, 11, 15, 18, 20];

#[inline]
pub(crate) fn exist_leaf_single(piece: usize) -> u32 {
    piece as u32
}

#[inline]
pub(crate) fn exist_leaf_pair_ordered(first: usize, second: usize) -> u32 {
    7 + (first * 7 + second) as u32
}

#[inline]
pub(crate) fn exist_leaf_pair_both(a: usize, b: usize) -> u32 {
    debug_assert!(a < b && b < 7);
    56 + SYM_PAIR_ROW[a] + (b - a - 1) as u32
}

impl ExistDag {
    // Pre-populate 77 shared terminal nodes:
    //   0..7:   single remaining piece -> TERMINAL_NODE
    //   7..56:  ordered pair (a, b) -> LEAF_1[b]
    //   56..77: unordered pair {a, b} (a < b) allowing both (a, b) and (b, a)
    pub(crate) fn init_static_nodes() -> (Vec<FlatDagNode>, Vec<ExistEdge>) {
        let mut nodes = Vec::with_capacity(EXIST_STATIC_NODE_COUNT as usize + 256);
        let mut edges = Vec::with_capacity(EXIST_STATIC_EDGE_COUNT + 512);
        for p in Piece::ALL {
            let start = edges.len() as u32;
            edges.push(ExistEdge::new(TERMINAL_NODE, p));
            nodes.push(FlatDagNode {
                edge_start: start,
                edge_len: 1,
            });
        }
        for a in Piece::ALL {
            for b in Piece::ALL {
                let start = edges.len() as u32;
                edges.push(ExistEdge::new(exist_leaf_single(b as usize), a));
                nodes.push(FlatDagNode {
                    edge_start: start,
                    edge_len: 1,
                });
            }
        }
        for a in 0..7usize {
            for b in (a + 1)..7usize {
                let start = edges.len() as u32;
                edges.push(ExistEdge::new(exist_leaf_single(b), Piece::ALL[a]));
                edges.push(ExistEdge::new(exist_leaf_single(a), Piece::ALL[b]));
                nodes.push(FlatDagNode {
                    edge_start: start,
                    edge_len: 2,
                });
            }
        }
        debug_assert_eq!(nodes.len(), EXIST_STATIC_NODE_COUNT as usize);
        debug_assert_eq!(edges.len(), EXIST_STATIC_EDGE_COUNT);
        (nodes, edges)
    }

    #[inline]
    pub(crate) fn edges(&self, node: u32) -> &[ExistEdge] {
        let meta = self.nodes[node as usize];
        let start = meta.edge_start as usize;
        &self.edges[start..start + meta.edge_len as usize]
    }
}

pub(crate) fn exist_dag_productive(dag: &mut ExistDag, node: u32) -> bool {
    match dag.productive[node as usize] {
        1 => return false,
        2 => return true,
        _ => {}
    }
    let meta = dag.nodes[node as usize];
    let start = meta.edge_start as usize;
    let end = start + meta.edge_len as usize;
    let mut productive = false;
    for index in start..end {
        let next = dag.edges[index].next();
        let edge_productive = next == TERMINAL_NODE || exist_dag_productive(dag, next);
        productive |= edge_productive;
    }
    dag.productive[node as usize] = if productive { 2 } else { 1 };
    productive
}

pub(crate) fn collect_exist_dag_orders(
    dag: &ExistDag,
    node: u32,
    depth: u8,
    order_bits: u64,
    out: &mut FastSet<u64>,
) {
    for edge in dag.edges(node) {
        let next = edge.next();
        if next != TERMINAL_NODE && dag.productive[next as usize] != 2 {
            continue;
        }
        let next_order = order_bits | ((edge.piece() as u64 + 1) << (depth as u32 * 3));
        if next == TERMINAL_NODE {
            out.insert(next_order);
        } else {
            collect_exist_dag_orders(dag, next, depth + 1, next_order, out);
        }
    }
}

pub(crate) const TERMINAL_NODE: u32 = u32::MAX;
pub(crate) const TERMINAL_LAST_PIECE_BASE: u32 = u32::MAX - 7;

#[inline]
pub(crate) fn terminal_last_piece_node(piece: Piece) -> u32 {
    TERMINAL_LAST_PIECE_BASE + piece as u32
}

#[inline]
pub(crate) fn is_terminal_node(node: u32) -> bool {
    node >= TERMINAL_LAST_PIECE_BASE
}

#[inline]
pub(crate) fn terminal_last_piece(node: u32) -> Option<Piece> {
    if (TERMINAL_LAST_PIECE_BASE..TERMINAL_NODE).contains(&node) {
        Piece::from_u8((node - TERMINAL_LAST_PIECE_BASE) as u8)
    } else {
        None
    }
}

// Three board-size planes store a 3-bit piece code (piece + 1) for every
// placed cell. This is 24 bytes instead of carrying seven u64 piece masks
// (56 bytes) through the enumeration path.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub(crate) struct CompactSolution {
    pub(crate) planes: [u64; 3],
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub(crate) struct DagPathState<Order = u64> {
    pub(crate) depth: u8,
    pub(crate) cleared_rows: u8,
    pub(crate) compact: CompactSolution,
    pub(crate) order: Order,
}
impl CompactSolution {
    #[inline]
    pub(crate) fn occupied(self) -> u64 {
        self.planes[0] | self.planes[1] | self.planes[2]
    }

    #[inline]
    pub(crate) fn with_piece_mask(mut self, piece: Piece, mask: u64) -> Self {
        let code = piece as u8 + 1;
        for bit in 0..3 {
            if code & (1 << bit) != 0 {
                self.planes[bit] |= mask;
            }
        }
        self
    }

    pub(crate) fn masks(self, height: u8) -> [u64; 7] {
        let mut out = [0u64; 7];
        for piece in Piece::ALL {
            let code = piece as u8 + 1;
            let mut mask = board_mask(height);
            for bit in 0..3 {
                if code & (1 << bit) != 0 {
                    mask &= self.planes[bit];
                } else {
                    mask &= !self.planes[bit];
                }
            }
            out[piece as usize] = mask & board_mask(height);
        }
        out
    }
}

const CLEARED_CELLS: [u64; 64] = {
    let mut table = [0; 64];
    let mut mask = 1usize;
    while mask < 64 {
        table[mask] = (table[mask >> 1] << 10) | ((mask as u64 & 1) * FULL_ROW);
        mask += 1;
    }
    table
};

#[inline]
pub(crate) fn covered_cells(occupied: u64, cleared: u8, full: u64) -> u64 {
    // Propagate down columns in original coordinates. Cleared rows cannot
    // cast a shadow, but the occupied mask still keeps those cells out.
    let mut shadow = occupied & !CLEARED_CELLS[cleared as usize];
    shadow |= shadow >> 10;
    shadow |= shadow >> 20;
    shadow |= shadow >> 40;
    shadow & !occupied & full
}

#[inline]
pub(crate) fn is_split(cleared_before: u8, mask: u64) -> bool {
    let span = (u64::MAX << mask.trailing_zeros()) & (u64::MAX >> mask.leading_zeros());
    CLEARED_CELLS[cleared_before as usize] & span != 0
}

// Precomputed un-cleared row indices for every 6-bit cleared_rows bitmask.
const AVAILABLE_LUT: [[u8; MAX_HEIGHT as usize]; 64] = {
    let mut table = [[0u8; MAX_HEIGHT as usize]; 64];
    let mut mask = 0usize;
    while mask < 64 {
        let mut an = 0usize;
        let mut r = 0u8;
        while r < MAX_HEIGHT {
            if mask & (1usize << r) == 0 {
                table[mask][an] = r;
                an += 1;
            }
            r += 1;
        }
        mask += 1;
    }
    table
};

// Maps a placement in the normalized current board back to the original rows.
// Unlike the legacy enumerator this returns only the current placement mask;
// previous colouring is not copied into the structural state.
#[inline]
pub(crate) fn map_placement_to_original(
    height: u8,
    cleared_rows: u8,
    piece: Piece,
    orientation: u8,
    x: i8,
    y: i8,
    raw_full_rows: u8,
) -> Option<(u8, u64)> {
    if cleared_rows == 0 {
        if y < 0 || y + crate::movement::MAX_Y[piece as usize][orientation as usize] >= height as i8
        {
            return None;
        }
        let original_mask = crate::movement::place_bits(piece, orientation, x, y);
        return Some((raw_full_rows, original_mask));
    }
    let cells = &CELLS[piece as usize][orientation as usize];
    let c = cleared_rows.count_ones() as i8;
    let an = (height as i8 - c) as usize;
    let available = &AVAILABLE_LUT[(cleared_rows & 63) as usize];
    let mut original_mask = 0u64;
    for &(dx, dy) in cells {
        let nx = x + dx;
        let ny = y + dy;
        if ny < c {
            return None;
        }
        let ai = (ny - c) as usize;
        if ai >= an {
            return None;
        }
        let orig = available[ai];
        original_mask |= 1u64 << (orig as u32 * 10 + nx as u32);
    }
    let mut next_cleared = cleared_rows;
    let mut new_full = raw_full_rows >> (c as u8);
    while new_full != 0 {
        let ai = new_full.trailing_zeros() as usize;
        new_full &= new_full - 1;
        if ai < an {
            next_cleared |= 1 << available[ai];
        }
    }
    Some((next_cleared, original_mask))
}

pub(crate) fn flat_dag_productive(dag: &mut FlatDag, node: u32) -> bool {
    match dag.productive[node as usize] {
        1 => return false,
        2 => return true,
        _ => {}
    }
    // Remaining piece counts strictly decrease across every non-terminal
    // edge, so this recursion cannot cycle.
    let meta = dag.nodes[node as usize];
    let start = meta.edge_start as usize;
    let end = start + meta.edge_len as usize;
    let mut productive = false;
    for index in start..end {
        let next = dag.edges[index].next;
        let edge_productive = is_terminal_node(next) || flat_dag_productive(dag, next);
        productive |= edge_productive;
    }
    dag.productive[node as usize] = if productive { 2 } else { 1 };
    productive
}

pub(crate) trait PackedOrder: Copy + Eq + std::hash::Hash {
    fn with_cost(self, cost: u8) -> Self;
}

impl PackedOrder for u32 {
    fn with_cost(self, cost: u8) -> Self {
        // Each leaf ID already needs at least 16 bytes of interval data on wasm32.
        debug_assert!(self < 1 << 28);
        (self << 4) | cost as u32
    }
}

impl PackedOrder for u64 {
    fn with_cost(self, cost: u8) -> Self {
        (self << 4) | cost as u64
    }
}

pub(crate) struct ReconstructionMemo<Order> {
    pub(crate) visits: u64,
    pub(crate) skipped: u64,
    enabled: bool,
    seen: FastMap<(u32, DagPathState<Order>), u8>,
}
pub(crate) fn collect_flat_dag_paths(
    height: u8,
    initial_board: u64,
    dag: &FlatDag,
    node: u32,
    path: DagPathState,
    out: &mut FastMap<CompactSolution, Vec<u64>>,
) -> ReconstructionMemo<u64> {
    let enabled = crate::order_language::OrderLanguage::path_count(dag, &[node]) >= 100_000;
    collect_flat_dag_paths_with_memo(
        height,
        initial_board,
        dag,
        node,
        path,
        enabled,
        out,
        &mut |order, piece, depth| Some(order | ((piece as u64 + 1) << (depth as u32 * 3))),
    )
}

#[test]
fn two_step_terminal_counts_last_piece_split_by_penultimate_clear() {
    let last = 3 | (3 << 20);
    let first = (7 << 10) | (4 << 20);
    let board = board_mask(3) ^ (first | last);
    let dag = FlatDag {
        nodes: vec![FlatDagNode {
            edge_start: 0,
            edge_len: 1,
        }],
        edges: vec![DagEdge::new(
            terminal_last_piece_node(Piece::O),
            Piece::L,
            0,
            0,
            1,
            7,
            board | first,
            3,
        )],
        productive: vec![2],
    };
    let mut paths = FastMap::default();
    collect_flat_dag_paths(3, board, &dag, 0, DagPathState::default(), &mut paths);
    let solution = CompactSolution::default()
        .with_piece_mask(Piece::L, first)
        .with_piece_mask(Piece::O, last);
    assert_eq!(paths[&solution].len(), 1);
    assert_eq!(paths[&solution][0] & 15, 1);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn collect_flat_dag_paths_with_memo<Order: PackedOrder>(
    height: u8,
    initial_board: u64,
    dag: &FlatDag,
    node: u32,
    path: DagPathState<Order>,
    enabled: bool,
    out: &mut FastMap<CompactSolution, Vec<Order>>,
    advance: &mut impl FnMut(Order, Piece, u8) -> Option<Order>,
) -> ReconstructionMemo<Order> {
    let mut memo = ReconstructionMemo {
        visits: 0,
        skipped: 0,
        enabled,
        seen: FastMap::default(),
    };
    let full_orig = board_mask(height);
    let init_masked = initial_board & full_orig;
    let counted = full_orig & !covered_cells(init_masked, path.cleared_rows, full_orig);
    walk_flat_dag_paths(
        height,
        init_masked,
        full_orig,
        counted,
        dag,
        node,
        path,
        0,
        out,
        &mut memo,
        advance,
    );
    // Do not retain request workspaces in the solver.
    memo.seen = FastMap::default();
    memo
}

#[allow(clippy::too_many_arguments)]
fn walk_flat_dag_paths<Order: PackedOrder>(
    height: u8,
    initial_board: u64,
    full_orig: u64,
    counted: u64,
    dag: &FlatDag,
    node: u32,
    path: DagPathState<Order>,
    cost: u8,
    out: &mut FastMap<CompactSolution, Vec<Order>>,
    memo: &mut ReconstructionMemo<Order>,
    advance: &mut impl FnMut(Order, Piece, u8) -> Option<Order>,
) {
    memo.visits += 1;
    if memo.enabled {
        let key = (node, path);
        if let Some(previous) = memo.seen.get_mut(&key) {
            if *previous <= cost {
                memo.skipped += 1;
                return;
            }
            *previous = cost;
        } else if memo.seen.len() < 200_000 {
            memo.seen.insert(key, cost);
        }
    }
    for edge in dag.edges(node) {
        if !is_terminal_node(edge.next) && dag.productive[edge.next as usize] != 2 {
            continue;
        }
        let piece = edge.piece();
        let Some(next_order) = advance(path.order, piece, path.depth) else {
            continue;
        };
        let last_piece = terminal_last_piece(edge.next);
        let order = if let Some(lp) = last_piece {
            let Some(order) = advance(next_order, lp, path.depth + 1) else {
                continue;
            };
            order
        } else {
            next_order
        };
        let Some((next_cleared, original_mask)) = map_placement_to_original(
            height,
            path.cleared_rows,
            piece,
            edge.orientation(),
            edge.x(),
            edge.y(),
            edge.raw_full_rows(),
        ) else {
            continue;
        };
        let next_compact = path.compact.with_piece_mask(piece, original_mask);
        let occupied = initial_board | next_compact.occupied();
        let mut next_cost = cost;
        if cost < 15 {
            next_cost += is_split(path.cleared_rows, original_mask) as u8;
            if edge.next != TERMINAL_NODE {
                next_cost += covered_cells(occupied, next_cleared, counted).count_ones() as u8;
            }
            next_cost = next_cost.min(15);
        }
        if is_terminal_node(edge.next) {
            let solution = if let Some(lp) = last_piece {
                // The final piece uniquely occupies the remaining 4 empty original cells.
                let last_mask = full_orig & !occupied;
                debug_assert_eq!(last_mask.count_ones(), 4);
                next_cost = (next_cost + is_split(next_cleared, last_mask) as u8).min(15);
                next_compact.with_piece_mask(lp, last_mask)
            } else {
                next_compact
            };
            let entry = out.entry(solution).or_default();
            let order = order.with_cost(next_cost);
            if entry.last() != Some(&order) {
                entry.push(order);
            }
        } else {
            walk_flat_dag_paths(
                height,
                initial_board,
                full_orig,
                counted,
                dag,
                edge.next,
                DagPathState {
                    depth: path.depth + 1,
                    cleared_rows: next_cleared,
                    compact: next_compact,
                    order,
                },
                next_cost,
                out,
                memo,
                advance,
            );
        }
    }
}
