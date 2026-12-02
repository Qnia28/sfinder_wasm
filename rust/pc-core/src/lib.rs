mod best_language;
mod board;
mod dag;
mod geometry;
mod hashing;
mod legal;
pub mod min_cover;
mod movement;
pub mod order_language;
mod pattern;
mod piece;
mod queue_codec;
pub mod queue_trie;
mod reverse;
mod single_queue;

use board::column_run_reject;
pub use board::{
    FULL_ROW, MAX_HEIGHT, WIDTH, board_mask, cleared_floor, full_board, has_imbalanced_split,
    has_isolated_cell, normalize_after_placement, row,
};
use dag::{
    CompactSolution, DagEdge, DagPathState, EXIST_STATIC_NODE_COUNT, ExistDag, ExistEdge, FlatDag,
    FlatDagNode, TERMINAL_NODE, collect_exist_dag_orders, collect_flat_dag_paths,
    collect_flat_dag_paths_with_memo, exist_dag_productive, exist_leaf_pair_both,
    exist_leaf_pair_ordered, exist_leaf_single, flat_dag_productive, map_placement_to_original,
};
pub use hashing::{FastBuildHasher, FastHasher, FastMap, FastSet};
pub use legal::LegalTables;
#[cfg(test)]
use legal::PackedBoards;
#[cfg(test)]
use movement::{raw_kicks, reachable_placements_bfs, valid_anchor_masks};
pub use movement::{
    CELLS, Placement, reachable_exact_locked, reachable_placements,
    reachable_placements_with_physics, tspin_kind_exact,
};
use movement::{MAX_X, MAX_Y, place_bits, reachable_placements_into_filtered};
pub use piece::{Physics, Piece};
use queue_trie::{LanguageCoverageScratch, QueueTrie, QueueTrieScratch};
use std::hash::Hash;
use std::rc::Rc;

// Canonical shifted 4-cell bit patterns for each (piece, orientation) anchored at (0, 0).
const CANON_SHAPES: [[u64; 4]; 7] = {
    let mut table = [[0u64; 4]; 7];
    let mut p = 0usize;
    while p < 7 {
        let mut o = 0usize;
        while o < 4 {
            let mut bits = 0u64;
            let mut k = 0usize;
            while k < 4 {
                let (dx, dy) = CELLS[p][o][k];
                bits |= 1u64 << (dy as u32 * 10 + dx as u32);
                k += 1;
            }
            table[p][o] = bits;
            o += 1;
        }
        p += 1;
    }
    table
};

// Exact O(1) geometric shape test for the final 4 empty cells of a PC board.
#[inline]
pub(crate) fn piece_fits_last_4(board: u64, p: Piece, height: u8) -> bool {
    let target = board_mask(height) & !board;
    if target == 0 {
        return false;
    }
    let min_y = target.trailing_zeros() / 10;
    let shifted_y = target >> (min_y * 10);
    if (shifted_y >> 40) != 0 {
        return false;
    }
    let cols = (shifted_y | (shifted_y >> 10) | (shifted_y >> 20) | (shifted_y >> 30)) & 0x3ff;
    let min_x = cols.trailing_zeros();
    let pattern = shifted_y >> min_x;
    let shapes = &CANON_SHAPES[p as usize];
    let max_x = &MAX_X[p as usize];
    let max_y = &MAX_Y[p as usize];
    let h = height as u32;
    (0..4).any(|o| {
        pattern == shapes[o]
            && min_x <= max_x[o] as u32
            && min_y + (max_y[o] as u32) < h
    })
}

#[derive(Clone)]
struct PlacementSet {
    placements: Rc<[Placement]>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Solution {
    pub masks: [u64; 7],
    pub order_count: u32,
}

#[derive(Clone, Debug)]
pub struct PatternSolutionCoverage {
    pub solution: Solution,
    // (case index, number of distinct playable piece orders for this solution)
    pub cases: Vec<(u32, u32)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
struct CompatPlacementCacheKey {
    board: u64,
    piece: Piece,
}

// Estimate retained payload plus conservative hash/Rc bookkeeping. This is a
// retention budget at request boundaries, not a peak-memory bound within DFS.
const PLACEMENT_CACHE_BUDGET_BYTES: usize = 8 * 1024 * 1024;

struct PlacementCacheEntry {
    set: PlacementSet,
    epoch: u64,
    bytes: usize,
}

fn trim_placement_cache<K: Copy + Eq + Hash>(
    cache: &mut FastMap<K, PlacementCacheEntry>,
    bytes: &mut usize,
    budget: usize,
) -> usize {
    if *bytes <= budget {
        return 0;
    }
    let mut entries: Vec<_> = cache
        .iter()
        .map(|(&key, entry)| (key, entry.epoch, entry.bytes))
        .collect();
    entries.sort_unstable_by(|a, b| b.1.cmp(&a.1));
    let mut keep = FastSet::default();
    let target = budget * 3 / 4;
    let mut retained = 0;
    for (key, _, cost) in entries {
        if retained + cost <= target {
            retained += cost;
            keep.insert(key);
        }
    }
    let before = cache.len();
    cache.retain(|key, _| keep.contains(key));
    if cache.capacity() > cache.len().saturating_mul(4).max(1024) {
        cache.shrink_to_fit();
    }
    *bytes = retained;
    before - cache.len()
}

fn evict_older_epochs<K: Copy + Eq + Hash>(
    cache: &mut FastMap<K, PlacementCacheEntry>,
    bytes: &mut usize,
    min_keep_epoch: u64,
) -> usize {
    let before = cache.len();
    let mut retained = 0usize;
    cache.retain(|_, entry| {
        if entry.epoch >= min_keep_epoch {
            retained += entry.bytes;
            true
        } else {
            false
        }
    });
    *bytes = retained;
    before - cache.len()
}

pub struct PcSolver {
    pub reconstruction_visits: u64,
    pub reconstruction_skipped: u64,
    pub probability_engine: u8,
    pub probability_node_budget: usize,
    pub probability_paths: u64,
    pub probability_language_nodes: u32,
    pub probability_fallback: bool,
    pub geometry_state_budget: usize,
    pub geometry_fallback: bool,
    pub best_engine: u8,
    pub best_language_budget: usize,
    pub best_language_nodes: u32,
    pub best_language_fallback: bool,
    pub probability_session_depth: u32,
    pub probability_dag_hits: u64,
    pub probability_dag_bytes: usize,
    pub(crate) probability_dags: FastMap<pattern::ProbabilityKey, pattern::ProbabilityGeometry>,
    height: u8,
    prune: bool,
    legal: Option<LegalTables>,
    // Keep the exact 40-bit fast-path key used by the 2..=4-line solver.
    placement_cache: FastMap<u64, PlacementCacheEntry>,
    // 5..=6-line compatibility boards can occupy bits 40..59, so they need
    // an explicit piece field instead of packing the piece above bit 40.
    compat_placement_cache: FastMap<CompatPlacementCacheKey, PlacementCacheEntry>,
    placement_cache_bytes: usize,
    compat_placement_cache_bytes: usize,
    placement_cache_oldest_epoch: u64,
    compat_placement_cache_oldest_epoch: u64,
    empty_placements: Rc<[Placement]>,
    placement_scratch: Vec<Placement>,
    cache_epoch: u64,
    cache_budget: usize,
    pub placement_cache_evictions: u64,
    pub nodes: u64,
    pub memo_hits: u64,
    pub placement_cache_hits: u64,
    pub placement_cache_misses: u64,
    pub legal_rejects: u64,
    probe_node_limit: u64,
    probe_exhausted: bool,
}
impl PcSolver {
    pub fn new(height: u8) -> Self {
        assert!((2..=6).contains(&height));
        Self {
            height,
            prune: true,
            legal: None,
            placement_cache: FastMap::default(),
            compat_placement_cache: FastMap::default(),
            placement_cache_bytes: 0,
            compat_placement_cache_bytes: 0,
            placement_cache_oldest_epoch: 0,
            compat_placement_cache_oldest_epoch: 0,
            empty_placements: Rc::from(Vec::<Placement>::new()),
            placement_scratch: Vec::with_capacity(64),
            cache_epoch: 0,
            cache_budget: PLACEMENT_CACHE_BUDGET_BYTES,
            placement_cache_evictions: 0,
            nodes: 0,
            memo_hits: 0,
            placement_cache_hits: 0,
            placement_cache_misses: 0,
            legal_rejects: 0,
            reconstruction_visits: 0,
            reconstruction_skipped: 0,
            probability_engine: 0,
            probability_node_budget: 200_000,
            probability_paths: 0,
            probability_language_nodes: 0,
            probability_fallback: false,
            geometry_state_budget: 200_000,
            geometry_fallback: false,
            best_engine: 0,
            best_language_budget: 200_000,
            best_language_nodes: 0,
            best_language_fallback: false,
            probability_session_depth: 0,
            probability_dag_hits: 0,
            probability_dag_bytes: 0,
            probability_dags: FastMap::default(),
            probe_node_limit: u64::MAX,
            probe_exhausted: false,
        }
    }
    pub fn set_prune(&mut self, v: bool) {
        if self.prune != v {
            self.prune = v;
            self.placement_cache.clear();
            self.compat_placement_cache.clear();
            self.placement_cache_bytes = 0;
            self.compat_placement_cache_bytes = 0;
            self.placement_cache_oldest_epoch = self.cache_epoch;
            self.compat_placement_cache_oldest_epoch = self.cache_epoch;
        }
    }
    pub fn load_legal_pack(&mut self, bytes: &[u8]) -> bool {
        match LegalTables::from_pack(bytes) {
            Some(t) => {
                self.legal = Some(t);
                self.placement_cache.clear();
                self.compat_placement_cache.clear();
                self.placement_cache_bytes = 0;
                self.compat_placement_cache_bytes = 0;
                true
            }
            None => false,
        }
    }
    #[inline]
    fn legal_accept(&mut self, b: u64) -> bool {
        let ok = self
            .legal
            .as_ref()
            .is_none_or(|t| t.accepts(b, self.height));
        if !ok {
            self.legal_rejects += 1
        }
        ok
    }
    // Legal-board tables use post-clear coordinates. Keep the caller's original
    // Fumen board for reconstructing row coordinates and normalize only the
    // board used by the legality check and search.
    #[inline]
    fn initial_search_board(&mut self, initial: u64) -> Option<u64> {
        let board = normalize_after_placement(initial, self.height);
        self.legal_accept(board).then_some(board)
    }
    pub fn legal_count(&self, stage: usize) -> usize {
        self.legal.as_ref().map_or(0, |t| t.count(stage))
    }
    pub fn legal_pack_version(&self) -> u8 {
        self.legal.as_ref().map_or(0, LegalTables::version)
    }
    pub fn legal_memory_bytes(&self) -> usize {
        self.legal.as_ref().map_or(0, LegalTables::memory_bytes)
    }
    pub fn stage8_oracle_entries(&self) -> usize {
        self.legal
            .as_ref()
            .map_or(0, LegalTables::stage8_oracle_entries)
    }
    pub fn stage9_oracle_entries(&self) -> usize {
        self.legal
            .as_ref()
            .map_or(0, LegalTables::stage9_oracle_entries)
    }
    pub fn placement_cache_entries(&self) -> usize {
        self.placement_cache.len() + self.compat_placement_cache.len()
    }

    pub fn placement_cache_estimated_bytes(&self) -> usize {
        self.placement_cache_bytes + self.compat_placement_cache_bytes
    }

    pub fn set_placement_cache_budget(&mut self, bytes: usize) {
        self.cache_budget = bytes.clamp(1024, 256 * 1024 * 1024);
        self.trim_cache_between_requests();
    }

    pub fn reset_stats(&mut self) {
        self.reconstruction_visits = 0;
        self.reconstruction_skipped = 0;
        self.probability_paths = 0;
        self.probability_language_nodes = 0;
        self.probability_fallback = false;
        self.nodes = 0;
        self.memo_hits = 0;
        self.placement_cache_hits = 0;
        self.placement_cache_misses = 0;
        self.placement_cache_evictions = 0;
        self.legal_rejects = 0
    }
    #[inline]
    fn cache_key(board: u64, p: Piece) -> u64 {
        board | ((p as u64) << 40)
    }
    #[inline]
    fn layer_cache_key(board: u64, p: Piece) -> u64 {
        debug_assert_eq!(board >> 60, 0);
        board | ((p as u64) << 60)
    }

    fn compute_placement_set(&mut self, board: u64, p: Piece) -> PlacementSet {
        self.placement_cache_misses += 1;
        let height = self.height;
        let prune = self.prune;
        let full = full_board(height);
        let mut legal_rejects = 0u64;
        let mut scratch = std::mem::take(&mut self.placement_scratch);
        {
            let legal = self.legal.as_ref();
            reachable_placements_into_filtered(
                board,
                p,
                height,
                Physics::Jstris,
                &mut scratch,
                |next| {
                    // These two topology prunes are deliberately kept on the established
                    // four-line fast path only. Compatibility mode filters impossible
                    // disconnected column runs once per cached board instead of per multiset.
                    if prune {
                        if height == 4 {
                            if has_isolated_cell(next) || has_imbalanced_split(next) {
                                return false;
                            }
                        } else if height > 4 && next != full && column_run_reject(next, height) {
                            return false;
                        }
                    }
                    if let Some(t) = legal
                        && !t.accepts(next, height)
                    {
                        legal_rejects += 1;
                        return false;
                    }
                    true
                },
            );
        }
        self.legal_rejects += legal_rejects;
        let placements = if scratch.is_empty() {
            Rc::clone(&self.empty_placements)
        } else {
            Rc::from(scratch.as_slice())
        };
        scratch.clear();
        self.placement_scratch = scratch;
        PlacementSet { placements }
    }

    fn compute_and_cache_placement_set(&mut self, board: u64, p: Piece) -> (PlacementSet, bool) {
        let set = self.compute_placement_set(board, p);
        let bytes = set.placements.len() * std::mem::size_of::<Placement>() + 96;
        // Enforce cache_budget in-flight while retaining the immediately prior
        // request epoch so consecutive warm requests do not wipe out hot entries
        // on their first deep miss.
        let min_keep_epoch = self.cache_epoch.saturating_sub(1);
        let inserted = if self.height <= 4 {
            if self.placement_cache_bytes + bytes > self.cache_budget
                && self.placement_cache_oldest_epoch < min_keep_epoch
            {
                self.placement_cache_evictions += evict_older_epochs(
                    &mut self.placement_cache,
                    &mut self.placement_cache_bytes,
                    min_keep_epoch,
                ) as u64;
                self.placement_cache_oldest_epoch = min_keep_epoch;
            }
            if self.placement_cache_bytes + bytes <= self.cache_budget {
                if self.placement_cache.is_empty() {
                    self.placement_cache_oldest_epoch = self.cache_epoch;
                }
                self.placement_cache_bytes += bytes;
                self.placement_cache.insert(
                    Self::cache_key(board, p),
                    PlacementCacheEntry {
                        set: set.clone(),
                        epoch: self.cache_epoch,
                        bytes,
                    },
                );
                true
            } else {
                false
            }
        } else {
            if self.compat_placement_cache_bytes + bytes > self.cache_budget
                && self.compat_placement_cache_oldest_epoch < min_keep_epoch
            {
                self.placement_cache_evictions += evict_older_epochs(
                    &mut self.compat_placement_cache,
                    &mut self.compat_placement_cache_bytes,
                    min_keep_epoch,
                ) as u64;
                self.compat_placement_cache_oldest_epoch = min_keep_epoch;
            }
            if self.compat_placement_cache_bytes + bytes <= self.cache_budget {
                if self.compat_placement_cache.is_empty() {
                    self.compat_placement_cache_oldest_epoch = self.cache_epoch;
                }
                self.compat_placement_cache_bytes += bytes;
                self.compat_placement_cache.insert(
                    CompatPlacementCacheKey { board, piece: p },
                    PlacementCacheEntry {
                        set: set.clone(),
                        epoch: self.cache_epoch,
                        bytes,
                    },
                );
                true
            } else {
                false
            }
        };
        (set, inserted)
    }

    fn placement_set(&mut self, board: u64, p: Piece) -> PlacementSet {
        if self.height <= 4 {
            let k = Self::cache_key(board, p);
            if let Some(v) = self.placement_cache.get_mut(&k) {
                self.placement_cache_hits += 1;
                v.epoch = self.cache_epoch;
                return v.set.clone();
            }
        } else {
            let k = CompatPlacementCacheKey { board, piece: p };
            if let Some(v) = self.compat_placement_cache.get_mut(&k) {
                self.placement_cache_hits += 1;
                v.epoch = self.cache_epoch;
                return v.set.clone();
            }
        }
        self.compute_and_cache_placement_set(board, p).0
    }
    // Lookup with an optional per-layer fallback cache used by wide BFS sweeps
    // when persistent cache_budget is already saturated. Preserves 100%
    // intra-request hit rate without bloating persistent WASM memory.
    pub(crate) fn placement_set_with_layer(
        &mut self,
        board: u64,
        p: Piece,
        layer_cache: &mut FastMap<u64, PlacementSet>,
    ) -> PlacementSet {
        if self.height <= 4 {
            let k = Self::cache_key(board, p);
            if let Some(v) = self.placement_cache.get_mut(&k) {
                self.placement_cache_hits += 1;
                v.epoch = self.cache_epoch;
                return v.set.clone();
            }
        } else {
            let k = CompatPlacementCacheKey { board, piece: p };
            if let Some(v) = self.compat_placement_cache.get_mut(&k) {
                self.placement_cache_hits += 1;
                v.epoch = self.cache_epoch;
                return v.set.clone();
            }
        }
        let lk = Self::layer_cache_key(board, p);
        if let Some(v) = layer_cache.get(&lk) {
            self.placement_cache_hits += 1;
            return v.clone();
        }
        let (set, inserted) = self.compute_and_cache_placement_set(board, p);
        if !inserted {
            layer_cache.insert(lk, set.clone());
        }
        set
    }

    // Compute placements using only the transient layer cache (never evicting
    // or polluting the persistent placement cache for deep one-shot states).
    fn placement_set_layer_only(
        &mut self,
        board: u64,
        p: Piece,
        layer_cache: &mut FastMap<u64, PlacementSet>,
    ) -> PlacementSet {
        if self.height <= 4 {
            let k = Self::cache_key(board, p);
            if let Some(v) = self.placement_cache.get_mut(&k) {
                self.placement_cache_hits += 1;
                v.epoch = self.cache_epoch;
                return v.set.clone();
            }
        } else {
            let k = CompatPlacementCacheKey { board, piece: p };
            if let Some(v) = self.compat_placement_cache.get_mut(&k) {
                self.placement_cache_hits += 1;
                v.epoch = self.cache_epoch;
                return v.set.clone();
            }
        }
        let lk = Self::layer_cache_key(board, p);
        if let Some(v) = layer_cache.get(&lk) {
            self.placement_cache_hits += 1;
            return v.clone();
        }
        let set = self.compute_placement_set(board, p);
        layer_cache.insert(lk, set.clone());
        set
    }

    // Generic final-piece fast path for any height 2..=6. Checks exact 4-cell
    // shape match + unobstructed hard-drop in O(1) before falling back to
    // stride-10 movement reachability only when overhangs sit above `target`.
    fn generic_finish_placement(&self, board: u64, p: Piece) -> Option<Placement> {
        let full = board_mask(self.height);
        let target = full & !board;
        if target.count_ones() != 4 {
            return None;
        }
        let mut t = target;
        let mut min_x = 10i8;
        let mut min_y = self.height as i8;
        while t != 0 {
            let bit = t.trailing_zeros() as usize;
            t &= t - 1;
            let x = (bit % 10) as i8;
            let y = (bit / 10) as i8;
            if x < min_x {
                min_x = x;
            }
            if y < min_y {
                min_y = y;
            }
        }
        let mut match_o = None;
        for o in 0..4u8 {
            if min_x <= MAX_X[p as usize][o as usize]
                && min_y + MAX_Y[p as usize][o as usize] < self.height as i8
                && place_bits(p, o, min_x, min_y) == target
            {
                match_o = Some(o);
                break;
            }
        }
        let o = match_o?;
        let mut above = (target << 10) & full;
        above |= (above << 10) & full;
        above |= (above << 20) & full;
        above |= (above << 10) & full;
        if (board & above) == 0 {
            return Some(Placement {
                piece: p,
                orientation: o,
                x: min_x,
                y: min_y,
                board: full,
                raw_board: full,
                cells: target,
            });
        }
        let mut scratch = Vec::with_capacity(4);
        reachable_placements_into_filtered(
            board,
            p,
            self.height,
            Physics::Jstris,
            &mut scratch,
            |next| next == full,
        );
        scratch.into_iter().find(|pl| pl.cells == target)
    }

    // Remove only h-4 complete bottom rows. Walls, spawn-relative height,
    // normalized floor and every remaining cell translate by the same amount.
    fn tail_board4(&self, board: u64) -> Option<(u64, u8)> {
        if self.height == 4 {
            return Some((board, 0));
        }
        if self.height < 4 {
            return None;
        }
        let delta = self.height - 4;
        if cleared_floor(board, self.height) < delta {
            return None;
        }
        Some((board >> (delta as u32 * 10), delta))
    }
    fn tail_finish_placement(&self, board: u64, p: Piece) -> Option<Option<Placement>> {
        let (reduced, delta) = self.tail_board4(board)?;
        self.legal
            .as_ref()?
            .stage9_finish_placement(reduced, p)
            .map(|placement| {
                placement.map(|mut pl| {
                    if delta != 0 {
                        pl.y += delta as i8;
                        pl.cells <<= delta as u32 * 10;
                        pl.raw_board = board | pl.cells;
                        pl.board = normalize_after_placement(pl.raw_board, self.height);
                    }
                    pl
                })
            })
    }

    // Fast zero-allocation lookup when exactly one tetromino remains.
    // Returns Some(pl_opt) when the finish oracle/fast-path handles it directly,
    // or None when the caller must fall back to placement_set() (e.g. 2..=4L without LGB2).
    #[inline]
    pub(crate) fn finish_placement_direct(&self, board: u64, p: Piece) -> Option<Option<Placement>> {
        if let Some(result) = self.tail_finish_placement(board, p) {
            return Some(result);
        }
        Some(self.generic_finish_placement(board, p))
    }

    // When exactly one tetromino remains, LGB2 contains the exact finishing
    // lock state.  Enumeration therefore keeps the same final geometry while
    // avoiding a full movement search.  LGB1 transparently falls back to the
    // normal placement cache.
    fn placement_set_for_remaining(&mut self, board: u64, p: Piece, remaining: u8) -> PlacementSet {
        if remaining == 1
            && let Some(result) = self.finish_placement_direct(board, p)
        {
            return match result {
                Some(pl) => PlacementSet {
                    placements: Rc::from([pl]),
                },
                None => PlacementSet {
                    placements: Rc::clone(&self.empty_placements),
                },
            };
        }
        self.placement_set(board, p)
    }

    #[inline]
    fn packed_piece(qbits: u64, index: u8) -> Option<Piece> {
        Piece::from_u8(((qbits >> (index as u32 * 3)) & 7) as u8)
    }

    #[inline]
    fn next_piece_mask(q: &[Piece], idx: u8, hold: u8, use_hold: bool) -> u8 {
        let n = q.len() as u8;
        let mut mask = 0u8;
        if idx < n {
            let cur = q[idx as usize];
            mask |= 1 << cur as u8;
            if use_hold {
                if hold == 7 {
                    if idx + 1 < n {
                        mask |= 1 << q[idx as usize + 1] as u8;
                    }
                } else {
                    mask |= 1 << hold;
                }
            }
        } else if use_hold && hold != 7 {
            mask |= 1 << hold;
        }
        mask
    }

    #[inline]
    fn next_piece_mask_packed(qbits: u64, qlen: u8, hold: u8, use_hold: bool) -> u8 {
        let mut mask = 0u8;
        if qlen > 0 {
            let cur = Self::packed_piece(qbits, 0).unwrap();
            mask |= 1 << cur as u8;
            if use_hold {
                if hold == 7 {
                    if qlen > 1 {
                        mask |= 1 << Self::packed_piece(qbits, 1).unwrap() as u8;
                    }
                } else {
                    mask |= 1 << hold;
                }
            }
        } else if use_hold && hold != 7 {
            mask |= 1 << hold;
        }
        mask
    }

    #[inline]
    pub(crate) fn stage8_pair_masks_exact(&self, board: u64) -> Option<&[u8; 7]> {
        let (reduced, _) = self.tail_board4(board)?;
        self.legal.as_ref()?.stage8_pair_masks_for(reduced)
    }

    #[inline]
    pub(crate) fn stage8_pair_exact(
        &self,
        board: u64,
        first: Piece,
        next_piece_mask: u8,
    ) -> Option<bool> {
        let masks = self.stage8_pair_masks_exact(board)?;
        Some((masks[first as usize] & next_piece_mask) != 0)
    }

    #[inline]
    pub(crate) fn stage8_allows_counts(&self, board: u64, remaining_counts: u32) -> bool {
        let Some(masks) = self.stage8_pair_masks_exact(board) else {
            return true;
        };
        let a = (remaining_counts.trailing_zeros() >> 2) as usize;
        let rest = remaining_counts - (1u32 << (a * 4));
        let b = (rest.trailing_zeros() >> 2) as usize;
        (masks[a] & (1u8 << b)) != 0 || (a != b && (masks[b] & (1u8 << a)) != 0)
    }

    #[inline]
    pub(crate) fn stage9_can_finish_exact(&self, board: u64, piece: Piece) -> Option<bool> {
        let (reduced, _) = self.tail_board4(board)?;
        self.legal.as_ref()?.stage9_can_finish(reduced, piece)
    }

    // Stage 8 has two tetrominoes left.  The oracle says which second piece
    // can follow a chosen first piece.  It is only a rejection test: when the
    // masks intersect we still enumerate exact first placements, preserving
    // all solution geometries.
    #[inline]
    fn stage8_pair_allows(
        &self,
        board: u64,
        first: Piece,
        next_piece_mask: u8,
        remaining: u8,
    ) -> bool {
        if remaining != 2 {
            return true;
        }
        self.stage8_pair_exact(board, first, next_piece_mask)
            .unwrap_or(true)
    }
    #[inline]
    fn trim_cache_between_requests(&mut self) {
        self.cache_epoch = self.cache_epoch.saturating_add(1);
        if self.height <= 4 {
            self.placement_cache_evictions += trim_placement_cache(
                &mut self.placement_cache,
                &mut self.placement_cache_bytes,
                self.cache_budget,
            ) as u64;
        } else {
            self.placement_cache_evictions += trim_placement_cache(
                &mut self.compat_placement_cache,
                &mut self.compat_placement_cache_bytes,
                self.cache_budget,
            ) as u64;
        }
    }

    // Existence-only pattern batch for 5..=6-line compatibility mode. It
    // shares the same multiset geometry DAG and queue-trie Hold projection as
    // full pattern enumeration, but skips solution-colour reconstruction.
    // This is the hot path for chance/solve-rate queries.
}

pub use queue_codec::{decode_queue_array, decode_queue_bits, encode_queue_ascii};
pub use reverse::{geometric_predecessor_pairs, geometric_predecessors};

#[cfg(test)]
mod tests;
