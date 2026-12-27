use pc_core::{CELLS, FULL_ROW, FastSet, Physics, Piece, board_mask, row};

use crate::clear_map::{
    ClearInfo, advance_cleared_fast, clear_info_table, mapped_masks, normalize_base,
};
use crate::common::{
    BatchOperation, BatchWorkspace, CongruentSolution, MAX_OPERATIONS, locked_next_board,
};
use crate::queue_cache::{QueuePrefixCache, piece_at};

fn max_piece_counts(queues: &[(u64, u8)]) -> [u8; 7] {
    let mut max_counts = [0u8; 7];
    for &(queue, len) in queues {
        let mut counts = [0u8; 7];
        for i in 0..len as usize {
            let piece = piece_at(queue, i) as usize;
            if piece < 7 {
                counts[piece] += 1;
            }
        }
        for i in 0..7 {
            max_counts[i] = max_counts[i].max(counts[i]);
        }
    }
    max_counts
}

// Only clears strictly between occupied piece rows can change its original mask.
// The order search proves which of these potential clears actually happened.
fn interior_clearable_rows(occupied: u64, height: u8) -> u8 {
    let mut rows = 0;
    for y in 1..height - 1 {
        if row(occupied, y) == FULL_ROW {
            rows |= 1 << y;
        }
    }
    rows
}

fn placements_on_rows(
    piece: Piece,
    height: u8,
    original_row: impl Fn(i8) -> u8,
    mut emit: impl FnMut(u64),
) {
    for cells in &CELLS[piece as usize] {
        let max_x = cells.iter().map(|&(x, _)| x).max().unwrap_or(0);
        let max_y = cells.iter().map(|&(_, y)| y).max().unwrap_or(0);
        for y in 0..=height as i8 - 1 - max_y {
            for x in 0..=9 - max_x {
                let mut mask = 0u64;
                for &(dx, dy) in cells {
                    mask |= 1u64 << (original_row(y + dy) as u32 * 10 + (x + dx) as u32);
                }
                emit(mask);
            }
        }
    }
}

fn geometric_placements(piece: Piece, height: u8, fill: u64, clearable: u8) -> Vec<BatchOperation> {
    let mut out = Vec::new();
    let mut seen = FastSet::default();
    let mut emit = |mask| {
        if mask & fill == mask && seen.insert(mask) {
            out.push(BatchOperation { piece, mask });
        }
    };
    placements_on_rows(piece, height, |y| y as u8, &mut emit);
    for cleared in 1..=clearable {
        if cleared & !clearable != 0 {
            continue;
        }
        // Number the surviving rows from zero, omitting the padded floor.
        let mut available = [0; 6];
        let mut len = 0;
        for y in 0..height {
            if cleared & (1 << y) == 0 {
                available[len] = y;
                len += 1;
            }
        }
        placements_on_rows(piece, len as u8, |y| available[y as usize], &mut emit);
    }
    out
}

fn valid_orders_boolean(
    base: u64,
    operations: &[BatchOperation],
    queue_cache: &mut QueuePrefixCache,
    height: u8,
    physics: Physics,
) -> Vec<u64> {
    if operations.len() > MAX_OPERATIONS || queue_cache.trie.perm.is_empty() {
        return Vec::new();
    }
    let (board, cleared_rows) = normalize_base(base, height);
    let maps = mapped_masks(operations, height);
    let infos = clear_info_table(height);
    let mut seen = FastSet::default();
    let mut valid = FastSet::default();

    #[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
    struct OrderStateKey {
        board: u64,
        order: u64,
        remaining: u16,
        cleared_rows: u8,
        depth: u8,
    }

    #[allow(clippy::too_many_arguments)]
    fn walk(
        operations: &[BatchOperation],
        maps: &[[u64; 64]],
        infos: &[ClearInfo; 64],
        queue_cache: &mut QueuePrefixCache,
        height: u8,
        physics: Physics,
        board: u64,
        cleared_rows: u8,
        remaining: u16,
        depth: u8,
        order: u64,
        seen: &mut FastSet<OrderStateKey>,
        valid: &mut FastSet<u64>,
    ) {
        if remaining == 0 {
            if queue_cache.any(order, depth) {
                valid.insert(order);
            }
            return;
        }
        let key = OrderStateKey {
            board,
            order,
            remaining,
            cleared_rows,
            depth,
        };
        if !seen.insert(key) {
            return;
        }
        let mut choices = remaining;
        while choices != 0 {
            let id = choices.trailing_zeros() as usize;
            choices &= choices - 1;
            let op = operations[id];
            let next_order = order | ((op.piece as u64) << (depth as u32 * 3));
            if !queue_cache.any(next_order, depth + 1) {
                continue;
            }
            let cells = maps[id][cleared_rows as usize];
            if cells == 0 {
                continue;
            }
            let Some(next_board) = locked_next_board(board, op.piece, cells, height, physics)
            else {
                continue;
            };
            let next_cleared = advance_cleared_fast(board, cells, cleared_rows, height, infos);
            walk(
                operations,
                maps,
                infos,
                queue_cache,
                height,
                physics,
                next_board,
                next_cleared,
                remaining & !(1 << id),
                depth + 1,
                next_order,
                seen,
                valid,
            );
        }
    }

    walk(
        operations,
        &maps,
        &infos,
        queue_cache,
        height,
        physics,
        board,
        cleared_rows,
        if operations.is_empty() {
            0
        } else {
            (1u16 << operations.len()) - 1
        },
        0,
        0,
        &mut seen,
        &mut valid,
    );
    let mut orders: Vec<u64> = valid.into_iter().collect();
    orders.sort_unstable();
    orders
}

// Root bitsets are indexed by (piece, required count). A branch intersects
// only the threshold for its new piece instead of scanning every root.
pub(crate) fn valid_orders_for_tiling(
    base: u64,
    operations: &[BatchOperation],
    queue_cache: &mut QueuePrefixCache,
    height: u8,
    physics: Physics,
) -> Vec<u64> {
    #[cfg(feature = "research")]
    let forced = queue_cache.order_engine;
    #[cfg(not(feature = "research"))]
    let forced = 0;
    let engine = if forced == 0 {
        if operations.len() >= 8 { 4 } else { 2 }
    } else {
        forced
    };
    if engine >= 3
        && let Some(orders) =
            valid_orders_frontier(base, operations, queue_cache, height, physics, engine == 4)
    {
        return orders;
    }

    #[cfg(feature = "research")]
    if engine >= 3 {
        queue_cache.order_fallback = true;
    }
    valid_orders_boolean(base, operations, queue_cache, height, physics)
}

fn valid_orders_frontier(
    base: u64,
    operations: &[BatchOperation],
    queues: &mut QueuePrefixCache,
    height: u8,
    physics: Physics,
    suffix: bool,
) -> Option<Vec<u64>> {
    use pc_core::order_language::OrderLanguage;
    type Key = (u64, u16, u8, u32);
    struct Collector<'a> {
        operations: &'a [BatchOperation],
        maps: Vec<[u64; 64]>,
        infos: [ClearInfo; 64],
        queues: &'a mut QueuePrefixCache,
        height: u8,
        physics: Physics,
        language: OrderLanguage,
        memo: pc_core::FastMap<Key, u32>,
        seen: FastSet<(Key, u64)>,
        words: FastSet<u64>,
        suffix: bool,
    }
    impl Collector<'_> {
        fn visit(
            &mut self,
            board: u64,
            remaining: u16,
            cleared: u8,
            frontier: u32,
            depth: u32,
            order: u64,
        ) -> Option<u32> {
            if frontier == u32::MAX || self.queues.frontiers[frontier as usize].is_empty() {
                return Some(0);
            }
            if remaining == 0 {
                if !self.suffix {
                    self.words.insert(order);
                }
                return Some(1);
            }
            let key = (board, remaining, cleared, frontier);
            if self.suffix {
                if let Some(&id) = self.memo.get(&key) {
                    return Some(id);
                }
            } else if !self.seen.insert((key, order)) {
                return Some(0);
            }
            if self.memo.len() + self.seen.len() >= self.queues.order_budget {
                return None;
            }
            let mut children = [0; 7];
            let mut choices = remaining;
            while choices != 0 {
                let id = choices.trailing_zeros() as usize;
                choices &= choices - 1;
                let op = self.operations[id];
                let next_frontier =
                    self.queues
                        .advance(frontier, op.piece, self.queues.order_budget)?;
                if next_frontier == u32::MAX {
                    continue;
                }
                let cells = self.maps[id][cleared as usize];
                if cells == 0 {
                    continue;
                }
                let Some(next_board) =
                    locked_next_board(board, op.piece, cells, self.height, self.physics)
                else {
                    continue;
                };
                let next_cleared =
                    advance_cleared_fast(board, cells, cleared, self.height, &self.infos);
                let child = self.visit(
                    next_board,
                    remaining & !(1 << id),
                    next_cleared,
                    next_frontier,
                    depth + 1,
                    order | ((op.piece as u64) << (depth * 3)),
                )?;
                if self.suffix {
                    children[op.piece as usize] =
                        self.language.union(children[op.piece as usize], child)?;
                }
            }
            if !self.suffix {
                return Some(0);
            }
            let node = self.language.node(children)?;
            self.memo.insert(key, node);
            Some(node)
        }
    }
    if operations.len() > MAX_OPERATIONS || queues.order_budget == 0 {
        return None;
    }
    let budget = queues.order_budget;
    let mut collector = Collector {
        operations,
        maps: mapped_masks(operations, height),
        infos: clear_info_table(height),
        queues,
        height,
        physics,
        language: OrderLanguage::new(budget),
        memo: pc_core::FastMap::default(),
        seen: FastSet::default(),
        words: FastSet::default(),
        suffix,
    };
    let (board, cleared) = normalize_base(base, height);
    let root = collector.visit(
        board,
        if operations.is_empty() {
            0
        } else {
            (1 << operations.len()) - 1
        },
        cleared,
        0,
        0,
        0,
    )?;
    if suffix {
        Some(collector.language.words(root))
    } else {
        let mut words: Vec<_> = collector.words.into_iter().collect();
        words.sort_unstable();
        Some(words)
    }
}

struct MultisetIndex {
    thresholds: Vec<Vec<u64>>,
    active: Vec<u64>,
    undo: Vec<(usize, u64)>,
}
impl MultisetIndex {
    fn new(roots: &[u32]) -> Self {
        let words = roots.len().div_ceil(64);
        let mut thresholds = vec![vec![0; words]; 7 * 16];
        for (id, &root) in roots.iter().enumerate() {
            for piece in 0..7 {
                for count in 0..=((root >> (piece * 4)) & 15) as usize {
                    thresholds[piece * 16 + count][id >> 6] |= 1 << (id & 63);
                }
            }
        }
        let mut active = vec![u64::MAX; words];
        if let Some(last) = active.last_mut()
            && !roots.len().is_multiple_of(64)
        {
            *last = (1 << (roots.len() & 63)) - 1;
        }
        Self {
            thresholds,
            active,
            undo: Vec::new(),
        }
    }
    fn restrict(&mut self, piece: usize, count: u8) -> bool {
        let threshold = &self.thresholds[piece * 16 + count as usize];
        let mut live = false;
        for (id, word) in self.active.iter_mut().enumerate() {
            let next = *word & threshold[id];
            if next != *word {
                self.undo.push((id, *word));
                *word = next;
            }
            live |= next != 0;
        }
        live
    }
    fn restore(&mut self, checkpoint: usize) {
        while self.undo.len() > checkpoint {
            let (id, old) = self.undo.pop().unwrap();
            self.active[id] = old;
        }
    }
}

// Vertical neighbors can span any run of cleared rows. Connect them even
// when those rows still contain untiled cells: tiling order is not lock order.
fn row_bridges(clearable: u8, height: u8) -> impl Fn(u64) -> u64 {
    let mut bridges = Vec::new();
    for lo in 0..height {
        for hi in lo + 2..height {
            if clearable & (1 << (hi - 1)) == 0 {
                break;
            }
            bridges.push((10 * lo, 10 * hi));
        }
    }
    move |component| {
        let mut neighbors = 0;
        for &(lo, hi) in &bridges {
            neighbors |= ((component >> lo) & FULL_ROW) << hi;
            neighbors |= ((component >> hi) & FULL_ROW) << lo;
        }
        neighbors
    }
}

fn components_divisible_by_four(mut remaining: u64, extra_neighbors: &impl Fn(u64) -> u64) -> bool {
    const LEFT: u64 = 0x004010040100401;
    const RIGHT: u64 = LEFT << 9;
    while remaining != 0 {
        let mut component = 1 << remaining.trailing_zeros();
        loop {
            let next = component
                | (remaining
                    & ((component << 10)
                        | (component >> 10)
                        | extra_neighbors(component)
                        | ((component & !RIGHT) << 1)
                        | ((component & !LEFT) >> 1)));
            if next == component {
                break;
            }
            component = next;
        }
        if !component.count_ones().is_multiple_of(4) {
            return false;
        }
        remaining &= !component;
    }
    true
}

struct AcceptedTilings {
    drawings: FastSet<[u64; 7]>,
    partitions: Vec<CongruentSolution>,
    limit: usize,
}

impl AcceptedTilings {
    fn new(limit: usize) -> Self {
        Self {
            drawings: FastSet::default(),
            partitions: Vec::new(),
            limit,
        }
    }

    fn over_limit(&self) -> bool {
        self.drawings.len() > self.limit
    }

    fn record(&mut self, operations: &[BatchOperation], orders: Vec<u64>) {
        if orders.is_empty() {
            return;
        }
        // The limit counts drawings, but each partition has its own playable orders.
        let mut key = [0u64; 7];
        for op in operations {
            key[op.piece as usize] |= op.mask;
        }
        self.drawings.insert(key);
        if !self.over_limit() {
            self.partitions.push(CongruentSolution {
                operations: operations.to_vec(),
                orders,
            });
        }
    }
}

struct CongruentSearch {
    base: u64,
    height: u8,
    physics: Physics,
    queue_cache: QueuePrefixCache,
    roots: MultisetIndex,
    max_counts: [u8; 7],
    placements: Vec<BatchOperation>,
    by_cell: [Vec<usize>; 60],
    by_piece: [Vec<usize>; 7],
    active: Vec<u64>,
    candidate_counts: [u16; 60],
    undo: Vec<usize>,
    negative: FastSet<(u64, u32)>,
    accepted: AcceptedTilings,
}

impl CongruentSearch {
    fn is_active(&self, id: usize) -> bool {
        self.active[id >> 6] & (1 << (id & 63)) != 0
    }
    fn deactivate(&mut self, id: usize) {
        if !self.is_active(id) {
            return;
        }
        self.active[id >> 6] &= !(1 << (id & 63));
        self.undo.push(id);
        let mut mask = self.placements[id].mask;
        while mask != 0 {
            let cell = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            self.candidate_counts[cell] -= 1;
        }
    }
    fn restore(&mut self, checkpoint: usize) {
        while self.undo.len() > checkpoint {
            let id = self.undo.pop().unwrap();
            self.active[id >> 6] |= 1 << (id & 63);
            let mut mask = self.placements[id].mask;
            while mask != 0 {
                let cell = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                self.candidate_counts[cell] += 1;
            }
        }
    }
    // Return geometric feasibility, independent of reachability and color.
    // Only proven negative geometry may enter the shared negative memo.
    fn recurse(
        &mut self,
        rem: u64,
        operations: &mut Vec<BatchOperation>,
        counts: &mut [u8; 7],
        packed_counts: u32,
        extra_neighbors: &impl Fn(u64) -> u64,
    ) -> bool {
        if rem == 0 {
            let orders = valid_orders_for_tiling(
                self.base,
                operations,
                &mut self.queue_cache,
                self.height,
                self.physics,
            );
            self.accepted.record(operations, orders);
            return true;
        }
        let key = (rem, packed_counts);
        if self.negative.contains(&key) {
            return false;
        }
        if !components_divisible_by_four(rem, extra_neighbors) {
            return false;
        }
        let mut best_cell = 0;
        let mut best_len = u16::MAX;
        let mut cells = rem;
        while cells != 0 {
            let cell = cells.trailing_zeros() as usize;
            cells &= cells - 1;
            let count = self.candidate_counts[cell];
            if count == 0 {
                return false;
            }
            if count < best_len {
                best_cell = cell;
                best_len = count;
                if count == 1 {
                    break;
                }
            }
        }
        // Placement IDs retain the previous per-cell insertion order.
        let candidates: Vec<_> = self.by_cell[best_cell]
            .iter()
            .copied()
            .filter(|&id| self.is_active(id))
            .collect();
        let mut feasible = false;
        for id in candidates {
            let op = self.placements[id];
            let piece = op.piece as usize;
            counts[piece] += 1;
            let root_checkpoint = self.roots.undo.len();
            if self.roots.restrict(piece, counts[piece]) {
                let checkpoint = self.undo.len();
                let mut mask = op.mask;
                while mask != 0 {
                    let cell = mask.trailing_zeros() as usize;
                    mask &= mask - 1;
                    for i in 0..self.by_cell[cell].len() {
                        self.deactivate(self.by_cell[cell][i]);
                    }
                }
                if counts[piece] == self.max_counts[piece] {
                    for i in 0..self.by_piece[piece].len() {
                        self.deactivate(self.by_piece[piece][i]);
                    }
                }
                operations.push(op);
                feasible |= self.recurse(
                    rem ^ op.mask,
                    operations,
                    counts,
                    packed_counts + (1 << (piece * 4)),
                    extra_neighbors,
                );
                operations.pop();
                self.restore(checkpoint);
            }
            self.roots.restore(root_checkpoint);
            counts[piece] -= 1;
            if self.accepted.over_limit() {
                return true;
            }
        }
        if !feasible && self.negative.len() < 65_536 {
            self.negative.insert(key);
        }
        feasible
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_congruent(
    ws: &mut BatchWorkspace,
    base: u64,
    fill: u64,
    height: u32,
    physics: Physics,
    use_hold: bool,
    max_solutions: usize,
    packed_max_counts: u32,
) -> bool {
    ws.congruent.clear();
    #[cfg(feature = "research")]
    {
        ws.research.order_fallback = false;
    }
    if !(2..=6).contains(&height) || max_solutions == 0 {
        return false;
    }
    let height = height as u8;
    if fill & !board_mask(height) != 0 {
        return false;
    }
    let cells = fill.count_ones();
    if !cells.is_multiple_of(4) {
        return true;
    }
    // A prefix is enough to test playability, but tiling order depends on the
    // candidate counts from the full queues.
    let max_counts = if packed_max_counts == 0 {
        max_piece_counts(&ws.queues)
    } else {
        std::array::from_fn(|piece| ((packed_max_counts >> (piece * 4)) & 0xf) as u8)
    };
    #[cfg(feature = "research")]
    let tiling_engine = ws.research.tiling_engine;
    #[cfg(not(feature = "research"))]
    let tiling_engine = 0;
    let clearable = interior_clearable_rows(base | fill, height);
    if tiling_engine == 1 || (tiling_engine == 0 && cells <= 16) {
        return run_congruent_scalar(
            ws,
            base,
            fill,
            height,
            physics,
            use_hold,
            max_solutions,
            max_counts,
            clearable,
        );
    }
    let roots: Vec<_> = pc_core::PcSolver::pattern_multiset_roots(
        &ws.queues.iter().map(|q| q.0).collect::<Vec<_>>(),
        &ws.queues.iter().map(|q| q.1).collect::<Vec<_>>(),
        (cells / 4) as u8,
        use_hold,
    )
    .into_iter()
    .collect();
    if roots.is_empty() {
        return true;
    }
    let mut placements = Vec::new();
    let mut by_cell: [Vec<usize>; 60] = std::array::from_fn(|_| Vec::new());
    let mut by_piece: [Vec<usize>; 7] = std::array::from_fn(|_| Vec::new());
    for piece in Piece::ALL {
        if max_counts[piece as usize] == 0 {
            continue;
        }
        for op in geometric_placements(piece, height, fill, clearable) {
            let id = placements.len();
            placements.push(op);
            by_piece[piece as usize].push(id);
            for (idx, bucket) in by_cell.iter_mut().enumerate().take(height as usize * 10) {
                if op.mask & (1u64 << idx) != 0 {
                    bucket.push(id);
                }
            }
        }
    }
    let mut search = CongruentSearch {
        base,
        height,
        physics,
        queue_cache: QueuePrefixCache::new(&ws.queues, use_hold),
        roots: MultisetIndex::new(&roots),
        max_counts,
        candidate_counts: std::array::from_fn(|i| by_cell[i].len() as u16),
        active: vec![u64::MAX; placements.len().div_ceil(64)],
        placements,
        by_cell,
        by_piece,
        undo: Vec::new(),
        negative: FastSet::default(),
        accepted: AcceptedTilings::new(max_solutions),
    };
    #[cfg(feature = "research")]
    {
        search.queue_cache.order_engine = ws.research.order_engine;
        search.queue_cache.order_budget = ws.research.order_budget.unwrap_or(200_000);
    }
    if clearable == 0 {
        search.recurse(fill, &mut Vec::new(), &mut [0u8; 7], 0, &|_| 0);
    } else {
        let bridges = row_bridges(clearable, height);
        search.recurse(fill, &mut Vec::new(), &mut [0u8; 7], 0, &bridges);
    }
    #[cfg(feature = "research")]
    {
        ws.research.order_fallback = search.queue_cache.order_fallback;
    }
    if search.accepted.over_limit() {
        return false;
    }
    ws.congruent = search.accepted.partitions;
    true
}

struct ScalarCongruentSearch {
    base: u64,
    height: u8,
    physics: Physics,
    queue_cache: QueuePrefixCache,
    multiset_roots: Vec<u32>,
    max_counts: [u8; 7],
    by_cell: [Vec<BatchOperation>; 60],
    accepted: AcceptedTilings,
}

impl ScalarCongruentSearch {
    fn recurse(&mut self, rem: u64, operations: &mut Vec<BatchOperation>, counts: &mut [u8; 7]) {
        if !self.multiset_roots.iter().any(|&root| {
            counts
                .iter()
                .enumerate()
                .all(|(piece, &used)| used as u32 <= (root >> (piece * 4)) & 15)
        }) {
            return;
        }
        if rem == 0 {
            let orders = valid_orders_for_tiling(
                self.base,
                operations,
                &mut self.queue_cache,
                self.height,
                self.physics,
            );
            self.accepted.record(operations, orders);
            return;
        }

        let mut best_cell = None;
        let mut best_len = usize::MAX;
        for idx in 0..self.height as usize * 10 {
            if rem & (1u64 << idx) == 0 {
                continue;
            }
            let count = self.by_cell[idx]
                .iter()
                .filter(|op| {
                    counts[op.piece as usize] < self.max_counts[op.piece as usize]
                        && op.mask & rem == op.mask
                })
                .take(best_len)
                .count();
            if count == 0 {
                return;
            }
            if count < best_len {
                best_cell = Some(idx);
                best_len = count;
                if count == 1 {
                    break;
                }
            }
        }
        let Some(idx) = best_cell else {
            return;
        };
        // Allocate only the chosen cell's candidates, retaining legacy order.
        let candidates: Vec<_> = self.by_cell[idx]
            .iter()
            .copied()
            .filter(|op| {
                counts[op.piece as usize] < self.max_counts[op.piece as usize]
                    && op.mask & rem == op.mask
            })
            .collect();
        for op in candidates {
            counts[op.piece as usize] += 1;
            operations.push(op);
            self.recurse(rem ^ op.mask, operations, counts);
            operations.pop();
            counts[op.piece as usize] -= 1;
            if self.accepted.over_limit() {
                return;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_congruent_scalar(
    ws: &mut BatchWorkspace,
    base: u64,
    fill: u64,
    height: u8,
    physics: Physics,
    use_hold: bool,
    max_solutions: usize,
    max_counts: [u8; 7],
    clearable: u8,
) -> bool {
    let mut by_cell: [Vec<BatchOperation>; 60] = std::array::from_fn(|_| Vec::new());
    for piece in Piece::ALL {
        for op in geometric_placements(piece, height, fill, clearable) {
            for (idx, bucket) in by_cell.iter_mut().enumerate().take(height as usize * 10) {
                if op.mask & (1u64 << idx) != 0 {
                    bucket.push(op);
                }
            }
        }
    }
    let mut search = ScalarCongruentSearch {
        base,
        height,
        physics,
        queue_cache: QueuePrefixCache::new(&ws.queues, use_hold),
        multiset_roots: pc_core::PcSolver::pattern_multiset_roots(
            &ws.queues.iter().map(|q| q.0).collect::<Vec<_>>(),
            &ws.queues.iter().map(|q| q.1).collect::<Vec<_>>(),
            (fill.count_ones() / 4) as u8,
            use_hold,
        )
        .into_iter()
        .collect(),
        max_counts,
        by_cell,
        accepted: AcceptedTilings::new(max_solutions),
    };
    #[cfg(feature = "research")]
    {
        search.queue_cache.order_engine = ws.research.order_engine;
        search.queue_cache.order_budget = ws.research.order_budget.unwrap_or(200_000);
    }
    search.recurse(fill, &mut Vec::new(), &mut [0u8; 7]);
    #[cfg(feature = "research")]
    {
        ws.research.order_fallback = search.queue_cache.order_fallback;
    }
    if search.accepted.over_limit() {
        return false;
    }
    ws.congruent = search.accepted.partitions;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_valid_drawings_consume_the_limit_or_retain_keys() {
        let mut accepted = AcceptedTilings::new(1);
        let op = |mask| BatchOperation {
            piece: Piece::I,
            mask,
        };
        accepted.record(&[op(15)], vec![]);
        assert!(accepted.drawings.is_empty());
        let column = 1u64 | (1 << 10) | (1 << 20) | (1 << 30);
        accepted.record(&[0, 10, 20, 30].map(|shift| op(15u64 << shift)), vec![0]);
        accepted.record(&[0, 1, 2, 3].map(|shift| op(column << shift)), vec![0]);
        assert!(!accepted.over_limit());
        assert_eq!(accepted.partitions.len(), 2);
        accepted.record(&[op(15)], vec![0]);
        assert!(accepted.over_limit());
        assert_eq!(accepted.partitions.len(), 2);
    }

    #[test]
    fn splits_require_every_row_in_each_gap_to_be_clearable() {
        for (piece, fill, gaps) in [
            (Piece::L, 1 | (7 << 30), 0b000110),
            (Piece::I, 1 | (1 << 20) | (1 << 30) | (1 << 50), 0b010010),
        ] {
            for rows in 0..64 {
                let fits = rows & gaps == gaps;
                let candidates = geometric_placements(piece, 6, fill, rows);
                assert_eq!(candidates.len(), usize::from(fits));
                assert_eq!(
                    components_divisible_by_four(fill, &row_bridges(rows, 6)),
                    fits
                );
            }
        }
    }
}
