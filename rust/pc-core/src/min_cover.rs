use crate::{FastMap, FastSet};
#[cfg(test)]
use std::collections::HashSet;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MinimumCoverResult {
    pub selected: Vec<u32>,
    pub quality: Vec<u32>,
    pub searched_states: u64,
}

#[path = "min_cover_primary.rs"]
mod primary;
pub use primary::{
    PrimaryKernelResult, exact_primary_cardinality_kernel, exact_primary_cardinality_kernel_csr,
};

#[path = "min_cover_refine.rs"]
mod refine;
pub use refine::refine_minimum_cover_quality_csr;

#[derive(Clone, Debug)]
struct FlatBitMatrix {
    words: usize,
    rows: usize,
    data: Vec<u64>,
}

impl FlatBitMatrix {
    fn new(rows: usize, words: usize) -> Self {
        Self {
            words,
            rows,
            data: vec![0u64; rows * words],
        }
    }

    #[inline]
    fn row(&self, r: usize) -> &[u64] {
        let start = r * self.words;
        &self.data[start..start + self.words]
    }

    #[inline]
    fn set_bit(&mut self, r: usize, col: usize) {
        self.data[r * self.words + (col >> 6)] |= 1u64 << (col & 63);
    }

    #[inline]
    fn popcount(&self, r: usize) -> u32 {
        self.row(r).iter().map(|w| w.count_ones()).sum()
    }
}

#[cfg(test)]
#[inline]
fn bit_is_set(words: &[u64], index: usize) -> bool {
    words[index >> 6] & (1u64 << (index & 63)) != 0
}

#[inline]
fn set_bit(words: &mut [u64], index: usize) {
    words[index >> 6] |= 1u64 << (index & 63);
}

#[inline]
fn clear_bit(words: &mut [u64], index: usize) {
    words[index >> 6] &= !(1u64 << (index & 63));
}

#[inline]
fn or_into(dst: &mut [u64], src: &[u64]) {
    for (d, s) in dst.iter_mut().zip(src) {
        *d |= *s;
    }
}

#[inline]
fn or_copy_into(dst: &mut Vec<u64>, base: &[u64], add: &[u64]) {
    dst.resize(base.len(), 0);
    for ((d, &b), &a) in dst.iter_mut().zip(base).zip(add) {
        *d = b | a;
    }
}

#[inline]
fn is_full(covered: &[u64], full: &[u64]) -> bool {
    covered.iter().zip(full).all(|(a, b)| a == b)
}

#[inline]
fn compute_uncovered(covered: &[u64], full: &[u64], out: &mut [u64]) -> usize {
    let mut rem = 0usize;
    for ((o, &c), &f) in out.iter_mut().zip(covered).zip(full) {
        let u = f & !c;
        *o = u;
        rem += u.count_ones() as usize;
    }
    rem
}

#[inline]
fn gain_uncovered(coverage: &[u64], uncovered: &[u64]) -> u32 {
    coverage
        .iter()
        .zip(uncovered)
        .map(|(&s, &u)| (s & u).count_ones())
        .sum()
}

#[inline]
fn compute_uncovered_nz(
    covered: &[u64],
    full: &[u64],
    out: &mut [u64],
    nz_words: &mut Vec<usize>,
) -> usize {
    let mut rem = 0usize;
    for (w, ((o, &c), &f)) in out.iter_mut().zip(covered).zip(full).enumerate() {
        let u = f & !c;
        *o = u;
        if u != 0 {
            nz_words.push(w);
            rem += u.count_ones() as usize;
        }
    }
    rem
}

#[inline]
fn gain_uncovered_nz(coverage: &[u64], uncovered: &[u64], nz_words: &[usize]) -> u32 {
    let mut g = 0u32;
    for &w in nz_words {
        g += (coverage[w] & uncovered[w]).count_ones();
    }
    g
}

#[inline]
fn covers_all_uncovered_nz(coverage: &[u64], uncovered: &[u64], nz_words: &[usize]) -> bool {
    for &w in nz_words {
        let u = uncovered[w];
        if (coverage[w] & u) != u {
            return false;
        }
    }
    true
}

#[inline]
fn first_uncovered_case_nz(uncovered: &[u64], nz_words: &[usize]) -> Option<usize> {
    let &w = nz_words.first()?;
    Some(w * 64 + uncovered[w].trailing_zeros() as usize)
}

// Exact equivalence to `remaining.div_ceil(max_gain) > max_slots`:
// returns true iff no candidate can cover at least `remaining.div_ceil(max_slots)` uncovered cases.
#[inline]
fn lower_bound_prunes(
    uncovered: &[u64],
    nz_words: &[usize],
    remaining: usize,
    max_slots: usize,
    first_case_candidates: &[u32],
    solution_coverage: &FlatBitMatrix,
    candidates_by_size: &[(u32, u32)],
) -> bool {
    if remaining == 0 {
        return false;
    }
    if max_slots == 0 {
        return true;
    }
    if max_slots == 1 {
        // One remaining slot must cover ALL uncovered cases, so it must belong
        // to the first uncovered case's candidate list.
        for &solution in first_case_candidates {
            if covers_all_uncovered_nz(
                solution_coverage.row(solution as usize),
                uncovered,
                nz_words,
            ) {
                return false;
            }
        }
        return true;
    }
    let min_needed = remaining.div_ceil(max_slots);
    for &(solution, static_size) in candidates_by_size {
        if (static_size as usize) < min_needed {
            return true;
        }
        if gain_uncovered_nz(
            solution_coverage.row(solution as usize),
            uncovered,
            nz_words,
        ) as usize
            >= min_needed
        {
            return false;
        }
    }
    true
}

#[inline]
fn available_lower_bound_prunes(
    uncovered: &[u64],
    nz_words: &[usize],
    remaining: usize,
    max_slots: usize,
    first_case_candidates: &[u32],
    solution_coverage: &FlatBitMatrix,
    candidates_by_size: &[(u32, u32)],
    selected: &[bool],
    excluded: &[bool],
) -> bool {
    if remaining == 0 {
        return false;
    }
    if max_slots == 0 {
        return true;
    }
    if max_slots == 1 {
        for &solution in first_case_candidates {
            let sol = solution as usize;
            if available_candidate(sol, selected, excluded)
                && covers_all_uncovered_nz(solution_coverage.row(sol), uncovered, nz_words)
            {
                return false;
            }
        }
        return true;
    }
    let min_needed = remaining.div_ceil(max_slots);
    for &(solution, static_size) in candidates_by_size {
        if (static_size as usize) < min_needed {
            return true;
        }
        let sol = solution as usize;
        if available_candidate(sol, selected, excluded)
            && gain_uncovered_nz(solution_coverage.row(sol), uncovered, nz_words) as usize
                >= min_needed
        {
            return false;
        }
    }
    true
}

// Exact inclusion-minimal row selection via hash dedup + rarest-candidate
// inverted index + O(1) stamp check. Preserves exact original row order.
fn minimal_row_indices_u32(rows: &[Vec<u32>], solution_count: usize) -> Vec<usize> {
    if rows.is_empty() {
        return Vec::new();
    }
    let mut seen: FastSet<&[u32]> = FastSet::default();
    seen.reserve(rows.len());
    let mut unique: Vec<usize> = Vec::with_capacity(rows.len());
    for (idx, row) in rows.iter().enumerate() {
        if seen.insert(row.as_slice()) {
            unique.push(idx);
        }
    }

    let mut cand_freq = vec![0u32; solution_count];
    for &orig in &unique {
        for &id in &rows[orig] {
            cand_freq[id as usize] += 1;
        }
    }

    let mut order: Vec<usize> = unique;
    order.sort_unstable_by_key(|&orig| (rows[orig].len(), orig));

    let mut kept_by_rep: Vec<Vec<usize>> = vec![Vec::new(); solution_count];
    let mut mark = vec![0u32; solution_count];
    let mut stamp = 0u32;
    let mut keep = vec![false; rows.len()];

    for orig in order {
        let row = &rows[orig];
        stamp = stamp.wrapping_add(1);
        if stamp == 0 {
            mark.fill(0);
            stamp = 1;
        }
        for &id in row {
            mark[id as usize] = stamp;
        }
        let mut dominated = false;
        'check: for &id in row {
            for &prior in &kept_by_rep[id as usize] {
                if rows[prior].iter().all(|&x| mark[x as usize] == stamp) {
                    dominated = true;
                    break 'check;
                }
            }
        }
        if !dominated {
            keep[orig] = true;
            let mut rep = row[0] as usize;
            let mut rep_freq = cand_freq[rep];
            for &id in &row[1..] {
                let f = cand_freq[id as usize];
                if f < rep_freq {
                    rep = id as usize;
                    rep_freq = f;
                }
            }
            kept_by_rep[rep].push(orig);
        }
    }

    (0..rows.len()).filter(|&i| keep[i]).collect()
}

fn minimal_active_id_rows(normalized: &[Vec<(u32, u32)>], solution_count: usize) -> Vec<Vec<u32>> {
    let id_rows: Vec<Vec<u32>> = normalized
        .iter()
        .map(|row| row.iter().map(|&(id, _)| id).collect())
        .collect();
    let kept = minimal_row_indices_u32(&id_rows, solution_count);
    kept.into_iter().map(|i| id_rows[i].clone()).collect()
}

// Build flat CSR case_candidates sorted stably by degree (so first_uncovered_case
// is identical to scanning all cases for minimum degree), plus flat coverage matrix
// and descending-size candidate order for early-exit lower bounds.
struct StaticCoverModel {
    full: Vec<u64>,
    case_offsets: Vec<u32>,
    case_ids: Vec<u32>,
    solution_coverage: FlatBitMatrix,
    candidates_by_size: Vec<(u32, u32)>,
}

impl StaticCoverModel {
    fn from_case_candidates(mut case_candidates: Vec<Vec<u32>>, solution_count: usize) -> Self {
        // Stable sort by row length preserves original active index tie-break.
        case_candidates.sort_by_key(Vec::len);
        let active_count = case_candidates.len();
        let words = active_count.div_ceil(64);
        let mut full = vec![u64::MAX; words];
        if let Some(last) = full.last_mut() {
            let rem = active_count & 63;
            if rem != 0 {
                *last = (1u64 << rem) - 1;
            }
        }
        let total_entries: usize = case_candidates.iter().map(Vec::len).sum();
        let mut case_offsets = Vec::with_capacity(active_count + 1);
        let mut case_ids = Vec::with_capacity(total_entries);
        let mut solution_coverage = FlatBitMatrix::new(solution_count, words);
        let mut sizes = vec![0u32; solution_count];
        case_offsets.push(0);
        for (active_case, ids) in case_candidates.into_iter().enumerate() {
            for id in ids {
                solution_coverage.set_bit(id as usize, active_case);
                sizes[id as usize] += 1;
                case_ids.push(id);
            }
            case_offsets.push(case_ids.len() as u32);
        }
        let mut candidates_by_size: Vec<(u32, u32)> = sizes
            .into_iter()
            .enumerate()
            .filter_map(|(id, sz)| (sz > 0).then_some((id as u32, sz)))
            .collect();
        candidates_by_size.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        Self {
            full,
            case_offsets,
            case_ids,
            solution_coverage,
            candidates_by_size,
        }
    }

    #[inline]
    fn case_slice(&self, case: usize) -> &[u32] {
        let start = self.case_offsets[case] as usize;
        let end = self.case_offsets[case + 1] as usize;
        &self.case_ids[start..end]
    }
}

fn greedy_cover(full: &[u64], solution_coverage: &FlatBitMatrix) -> Option<Vec<u32>> {
    let words = full.len();
    let mut covered = vec![0u64; words];
    let mut uncovered = vec![0u64; words];
    let mut selected = Vec::new();
    while compute_uncovered(&covered, full, &mut uncovered) > 0 {
        let mut best = None;
        let mut best_gain = 0u32;
        for solution in 0..solution_coverage.rows {
            let current_gain = gain_uncovered(solution_coverage.row(solution), &uncovered);
            if current_gain > best_gain {
                best = Some(solution);
                best_gain = current_gain;
            }
        }
        let solution = best?;
        if best_gain == 0 {
            return None;
        }
        selected.push(solution as u32);
        or_into(&mut covered, solution_coverage.row(solution));
    }
    Some(selected)
}

struct CardinalitySearch<'a> {
    covered_buffers: Vec<Vec<u64>>,
    branches_scratch: Vec<(u32, u32)>,
    nz_scratch: Vec<usize>,
    model: &'a StaticCoverModel,
    best_count: usize,
    best_selected: Vec<u32>,
    best_depth_by_covered: FastMap<Vec<u64>, usize>,
    searched_states: u64,
}

impl CardinalitySearch<'_> {
    fn run(&mut self, covered: &[u64], selected: &mut Vec<u32>) {
        self.searched_states += 1;
        let depth = selected.len();
        if is_full(covered, &self.model.full) {
            if depth < self.best_count {
                self.best_count = depth;
                self.best_selected.clear();
                self.best_selected.extend_from_slice(selected);
                self.best_selected.sort_unstable();
            }
            return;
        }
        if depth >= self.best_count {
            return;
        }
        if let Some(&previous) = self.best_depth_by_covered.get(covered)
            && previous <= depth
        {
            return;
        }
        self.best_depth_by_covered.insert(covered.to_vec(), depth);

        let mut uncovered = self.covered_buffers.pop().unwrap_or_default();
        uncovered.resize(self.model.full.len(), 0);
        let nz_start = self.nz_scratch.len();
        let remaining =
            compute_uncovered_nz(covered, &self.model.full, &mut uncovered, &mut self.nz_scratch);
        let nz = &self.nz_scratch[nz_start..];
        let Some(case) = first_uncovered_case_nz(&uncovered, nz) else {
            self.nz_scratch.truncate(nz_start);
            self.covered_buffers.push(uncovered);
            return;
        };
        let case_cands = self.model.case_slice(case);
        let max_slots = self.best_count.saturating_sub(1).saturating_sub(depth);
        if lower_bound_prunes(
            &uncovered,
            nz,
            remaining,
            max_slots,
            case_cands,
            &self.model.solution_coverage,
            &self.model.candidates_by_size,
        ) {
            self.nz_scratch.truncate(nz_start);
            self.covered_buffers.push(uncovered);
            return;
        }

        let b_start = self.branches_scratch.len();
        for &solution in case_cands {
            let g = gain_uncovered_nz(
                self.model.solution_coverage.row(solution as usize),
                &uncovered,
                nz,
            );
            self.branches_scratch.push((solution, g));
        }
        self.nz_scratch.truncate(nz_start);
        self.covered_buffers.push(uncovered);
        self.branches_scratch[b_start..].sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

        let b_end = self.branches_scratch.len();
        for idx in b_start..b_end {
            let solution = self.branches_scratch[idx].0;
            let mut next = self.covered_buffers.pop().unwrap_or_default();
            or_copy_into(&mut next, covered, self.model.solution_coverage.row(solution as usize));
            selected.push(solution);
            self.run(&next, selected);
            self.covered_buffers.push(next);
            selected.pop();
        }
        self.branches_scratch.truncate(b_start);
    }
}

fn quality_vector(
    raw_cases: &[Vec<(u32, u32)>],
    selected: &[u32],
    solution_count: usize,
) -> Vec<u32> {
    let mut chosen = vec![false; solution_count];
    for &solution in selected {
        chosen[solution as usize] = true;
    }
    let mut scores = Vec::with_capacity(raw_cases.len());
    for case in raw_cases {
        let mut best = 0u32;
        for &(solution, quality) in case {
            if chosen[solution as usize] {
                best = best.max(quality);
            }
        }
        scores.push(best);
    }
    scores.sort_unstable();
    scores
}

#[inline]
fn quality_better(candidate: &[u32], current: Option<&[u32]>) -> bool {
    let Some(current) = current else {
        return true;
    };
    for (a, b) in candidate.iter().zip(current) {
        if a != b {
            return a > b;
        }
    }
    false
}

const QUALITY_HISTOGRAM_SWITCH_COMPLETE_COVERS: u64 = 64;

#[inline]
fn histogram_better(candidate: &[usize], current: &[usize]) -> bool {
    for (a, b) in candidate.iter().zip(current) {
        if a != b {
            return a < b;
        }
    }
    false
}

#[derive(Clone, Debug)]
struct QualityHistogramState {
    quality_values: Vec<u32>,
    class_mult: Vec<usize>,
    sol_class_offsets: Vec<u32>,
    sol_class_entries: Vec<(u32, u32)>,
    class_stack_offsets: Vec<u32>,
    active_stack: Vec<u32>,
    active_len: Vec<u16>,
    histogram: Vec<usize>,
}

impl QualityHistogramState {
    #[cfg(test)]
    fn build(raw_cases: &[Vec<(u32, u32)>], solution_count: usize, selected: &[u32]) -> Self {
        Self::build_with_depth(raw_cases, solution_count, selected, solution_count)
    }

    fn build_with_depth(
        raw_cases: &[Vec<(u32, u32)>],
        solution_count: usize,
        selected: &[u32],
        max_depth: usize,
    ) -> Self {
        let mut quality_values = vec![0u32];
        for case in raw_cases {
            for &(_, quality) in case {
                quality_values.push(quality);
            }
        }
        quality_values.sort_unstable();
        quality_values.dedup();
        let mut quality_to_rank: FastMap<u32, u32> = FastMap::default();
        quality_to_rank.reserve(quality_values.len());
        for (rank, &quality) in quality_values.iter().enumerate() {
            quality_to_rank.insert(quality, rank as u32);
        }

        let mut class_map: FastMap<Vec<(u32, u32)>, usize> = FastMap::default();
        class_map.reserve(raw_cases.len());
        let mut class_mult: Vec<usize> = Vec::new();
        let mut class_deg: Vec<usize> = Vec::new();
        let mut class_entries_flat: Vec<(u32, u32, u32)> = Vec::new();
        let mut sol_deg = vec![0u32; solution_count];
        let mut key_buf: Vec<(u32, u32)> = Vec::new();
        for case in raw_cases {
            key_buf.clear();
            key_buf.extend(
                case.iter()
                    .map(|&(solution, quality)| (solution, quality_to_rank[&quality])),
            );
            if let Some(&class_id) = class_map.get(&key_buf) {
                class_mult[class_id] += 1;
            } else {
                let class_id = class_mult.len();
                for &(solution, rank) in &key_buf {
                    sol_deg[solution as usize] += 1;
                    class_entries_flat.push((solution, class_id as u32, rank));
                }
                class_map.insert(key_buf.clone(), class_id);
                class_mult.push(1);
                class_deg.push(key_buf.len());
            }
        }
        let mut sol_class_offsets = vec![0u32; solution_count + 1];
        let mut sol_write = vec![0u32; solution_count];
        let mut pos = 0u32;
        for id in 0..solution_count {
            sol_class_offsets[id] = pos;
            sol_write[id] = pos;
            pos += sol_deg[id];
        }
        sol_class_offsets[solution_count] = pos;
        let mut sol_class_entries = vec![(0u32, 0u32); pos as usize];
        for (solution, class_id, rank) in class_entries_flat {
            let wp = sol_write[solution as usize] as usize;
            sol_write[solution as usize] += 1;
            sol_class_entries[wp] = (class_id, rank);
        }

        let class_count = class_mult.len();
        let depth_cap = max_depth.max(selected.len());
        let mut class_stack_offsets = Vec::with_capacity(class_count);
        let mut total_stack_slots = 0usize;
        for &deg in &class_deg {
            class_stack_offsets.push(total_stack_slots as u32);
            // Each row class can receive at most min(depth_cap, deg) pushes,
            // plus slot 0 holding the empty-cover baseline rank 0.
            total_stack_slots += deg.min(depth_cap) + 1;
        }
        let mut histogram = vec![0usize; quality_to_rank.len()];
        histogram[0] = raw_cases.len();
        let mut state = Self {
            quality_values,
            class_mult,
            sol_class_offsets,
            sol_class_entries,
            class_stack_offsets,
            active_stack: vec![0u32; total_stack_slots],
            active_len: vec![0u16; class_count],
            histogram,
        };
        for &solution in selected {
            state.push(solution);
        }
        state
    }

    fn push(&mut self, solution: u32) {
        let s = self.sol_class_offsets[solution as usize] as usize;
        let e = self.sol_class_offsets[solution as usize + 1] as usize;
        for &(class_id_u32, rank) in &self.sol_class_entries[s..e] {
            let cid = class_id_u32 as usize;
            let len = self.active_len[cid] as usize;
            let base = self.class_stack_offsets[cid] as usize;
            let old_max = self.active_stack[base + len];
            let new_max = old_max.max(rank);
            self.active_stack[base + len + 1] = new_max;
            self.active_len[cid] = (len + 1) as u16;
            if old_max != new_max {
                let multiplicity = self.class_mult[cid];
                self.histogram[old_max as usize] -= multiplicity;
                self.histogram[new_max as usize] += multiplicity;
            }
        }
    }

    fn pop(&mut self, solution: u32) {
        let s = self.sol_class_offsets[solution as usize] as usize;
        let e = self.sol_class_offsets[solution as usize + 1] as usize;
        for &(class_id_u32, _) in &self.sol_class_entries[s..e] {
            let cid = class_id_u32 as usize;
            let len = self.active_len[cid] as usize;
            debug_assert!(len > 0);
            let base = self.class_stack_offsets[cid] as usize;
            let old_max = self.active_stack[base + len];
            let new_max = self.active_stack[base + len - 1];
            self.active_len[cid] = (len - 1) as u16;
            if old_max != new_max {
                let multiplicity = self.class_mult[cid];
                self.histogram[old_max as usize] -= multiplicity;
                self.histogram[new_max as usize] += multiplicity;
            }
        }
    }

    fn histogram_for_quality_vector(&self, quality: &[u32]) -> Vec<usize> {
        let mut histogram = vec![0usize; self.quality_values.len()];
        for &value in quality {
            let rank = self
                .quality_values
                .binary_search(&value)
                .expect("quality vector value must exist in compressed ranks");
            histogram[rank] += 1;
        }
        histogram
    }

    #[cfg(test)]
    fn quality_vector(&self) -> Vec<u32> {
        self.quality_vector_from_histogram(&self.histogram)
    }

    fn quality_vector_from_histogram(&self, histogram: &[usize]) -> Vec<u32> {
        let mut quality = Vec::with_capacity(histogram.iter().sum());
        for (rank, &count) in histogram.iter().enumerate() {
            quality.extend(std::iter::repeat_n(self.quality_values[rank], count));
        }
        quality
    }
}

struct BestSetSearch<'a, const PARTITION: bool> {
    covered_buffers: Vec<Vec<u64>>,
    branches_scratch: Vec<(u32, u32)>,
    nz_scratch: Vec<usize>,
    selected_flags: Vec<bool>,
    sibling_excluded: Vec<bool>,
    exclusion_trail: Vec<u32>,
    model: &'a StaticCoverModel,
    raw_cases: &'a [Vec<(u32, u32)>],
    solution_count: usize,
    best_count: usize,
    completed: FastSet<Vec<u32>>,
    best_selected: Option<Vec<u32>>,
    best_quality: Option<Vec<u32>>,
    best_histogram: Option<Vec<usize>>,
    histogram_switch_after: u64,
    quality_histogram: Option<QualityHistogramState>,
    searched_states: u64,
    state_budget: Option<u64>,
    budget_exceeded: bool,
}

impl<const PARTITION: bool> BestSetSearch<'_, PARTITION> {
    fn maybe_activate_histogram(&mut self, selected: &[u32]) {
        if self.quality_histogram.is_some()
            || (self.completed.len() as u64) < self.histogram_switch_after
        {
            return;
        }
        let state = QualityHistogramState::build_with_depth(
            self.raw_cases,
            self.solution_count,
            selected,
            self.best_count,
        );
        self.best_histogram = self
            .best_quality
            .as_deref()
            .map(|quality| state.histogram_for_quality_vector(quality));
        self.quality_histogram = Some(state);
    }

    fn consider(&mut self, selected: &[u32]) {
        let mut stable = selected.to_vec();
        stable.sort_unstable();
        if self.completed.contains(&stable) {
            return;
        }
        self.completed.insert(stable.clone());

        self.maybe_activate_histogram(selected);
        if let Some(state) = self.quality_histogram.as_ref() {
            let replace = match self.best_histogram.as_deref() {
                None => true,
                Some(current) if histogram_better(&state.histogram, current) => true,
                Some(current) if state.histogram.as_slice() == current => self
                    .best_selected
                    .as_deref()
                    .is_none_or(|cur| stable.as_slice() < cur),
                Some(_) => false,
            };
            if replace {
                self.best_selected = Some(stable);
                self.best_histogram = Some(state.histogram.clone());
                self.best_quality = None;
            }
            return;
        }

        let quality = quality_vector(self.raw_cases, &stable, self.solution_count);
        let replace = quality_better(&quality, self.best_quality.as_deref())
            || (self.best_quality.as_deref() == Some(quality.as_slice())
                && self
                    .best_selected
                    .as_deref()
                    .is_none_or(|current| stable.as_slice() < current));
        if replace {
            self.best_selected = Some(stable);
            self.best_quality = Some(quality);
        }
    }

    fn finish_quality(&self, selected: &[u32]) -> Vec<u32> {
        if let Some(q) = self.best_quality.as_ref() {
            return q.clone();
        }
        if let (Some(state), Some(hist)) = (self.quality_histogram.as_ref(), self.best_histogram.as_ref()) {
            return state.quality_vector_from_histogram(hist);
        }
        quality_vector(self.raw_cases, selected, self.solution_count)
    }

    fn run(&mut self, covered: &[u64], selected: &mut Vec<u32>) {
        if self.budget_exceeded {
            return;
        }
        if self
            .state_budget
            .is_some_and(|budget| self.searched_states >= budget)
        {
            self.budget_exceeded = true;
            return;
        }
        self.searched_states += 1;
        if is_full(covered, &self.model.full) {
            if selected.len() == self.best_count {
                self.consider(selected);
            }
            return;
        }
        if selected.len() >= self.best_count {
            return;
        }

        let mut uncovered = self.covered_buffers.pop().unwrap_or_default();
        uncovered.resize(self.model.full.len(), 0);
        let nz_start = self.nz_scratch.len();
        let remaining =
            compute_uncovered_nz(covered, &self.model.full, &mut uncovered, &mut self.nz_scratch);
        let nz = &self.nz_scratch[nz_start..];
        let Some(case) = first_uncovered_case_nz(&uncovered, nz) else {
            self.nz_scratch.truncate(nz_start);
            self.covered_buffers.push(uncovered);
            return;
        };
        let case_cands = self.model.case_slice(case);
        let max_slots = self.best_count - selected.len();
        if lower_bound_prunes(
            &uncovered,
            nz,
            remaining,
            max_slots,
            case_cands,
            &self.model.solution_coverage,
            &self.model.candidates_by_size,
        ) {
            self.nz_scratch.truncate(nz_start);
            self.covered_buffers.push(uncovered);
            return;
        }

        let b_start = self.branches_scratch.len();
        for &solution in case_cands {
            if PARTITION && self.sibling_excluded[solution as usize] {
                continue;
            }
            let g = gain_uncovered_nz(
                self.model.solution_coverage.row(solution as usize),
                &uncovered,
                nz,
            );
            self.branches_scratch.push((solution, g));
        }
        self.nz_scratch.truncate(nz_start);
        self.covered_buffers.push(uncovered);
        self.branches_scratch[b_start..].sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

        let b_end = self.branches_scratch.len();
        let exclusion_checkpoint = self.exclusion_trail.len();
        for idx in b_start..b_end {
            let solution = self.branches_scratch[idx].0;
            if self.selected_flags[solution as usize] {
                continue;
            }
            let mut next = self.covered_buffers.pop().unwrap_or_default();
            or_copy_into(&mut next, covered, self.model.solution_coverage.row(solution as usize));
            self.selected_flags[solution as usize] = true;
            selected.push(solution);
            if let Some(state) = self.quality_histogram.as_mut() {
                state.push(solution);
            }
            self.run(&next, selected);
            self.covered_buffers.push(next);
            if let Some(state) = self.quality_histogram.as_mut() {
                state.pop(solution);
            }
            selected.pop();
            self.selected_flags[solution as usize] = false;
            if PARTITION {
                self.sibling_excluded[solution as usize] = true;
                self.exclusion_trail.push(solution);
                if self.budget_exceeded {
                    break;
                }
            }
        }
        self.branches_scratch.truncate(b_start);
        if PARTITION {
            for &solution in &self.exclusion_trail[exclusion_checkpoint..] {
                self.sibling_excluded[solution as usize] = false;
            }
            self.exclusion_trail.truncate(exclusion_checkpoint);
        }
    }
}

/// Exact minimum-cardinality set cover without secondary quality enumeration.
pub fn exact_minimum_cardinality_cover(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
) -> Option<MinimumCoverResult> {
    if raw_cases.is_empty() {
        return Some(MinimumCoverResult {
            selected: Vec::new(),
            quality: Vec::new(),
            searched_states: 0,
        });
    }
    if solution_count == 0 || raw_cases.iter().any(Vec::is_empty) {
        return None;
    }

    let mut id_rows = Vec::with_capacity(raw_cases.len());
    for case in raw_cases {
        let mut ids: Vec<u32> = case.iter().map(|&(solution, _)| solution).collect();
        ids.sort_unstable();
        ids.dedup();
        if ids.iter().any(|&solution| solution as usize >= solution_count) || ids.is_empty() {
            return None;
        }
        id_rows.push(ids);
    }

    let kept = minimal_row_indices_u32(&id_rows, solution_count);
    let case_candidates: Vec<Vec<u32>> = kept.into_iter().map(|i| id_rows[i].clone()).collect();
    let model = StaticCoverModel::from_case_candidates(case_candidates, solution_count);

    let greedy = greedy_cover(&model.full, &model.solution_coverage)?;
    let mut greedy_stable = greedy;
    greedy_stable.sort_unstable();
    let words = model.full.len();
    let mut search = CardinalitySearch {
        covered_buffers: Vec::new(),
        branches_scratch: Vec::new(),
        nz_scratch: Vec::new(),
        model: &model,
        best_count: greedy_stable.len(),
        best_selected: greedy_stable,
        best_depth_by_covered: FastMap::default(),
        searched_states: 0,
    };
    search.run(&vec![0u64; words], &mut Vec::new());
    Some(MinimumCoverResult {
        selected: search.best_selected,
        quality: Vec::new(),
        searched_states: search.searched_states,
    })
}

fn exact_minimum_cover_with_histogram_switch(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    histogram_switch_after: u64,
) -> Option<MinimumCoverResult> {
    if raw_cases.is_empty() {
        return Some(MinimumCoverResult {
            selected: Vec::new(),
            quality: Vec::new(),
            searched_states: 0,
        });
    }
    if solution_count == 0 || raw_cases.iter().any(Vec::is_empty) {
        return None;
    }

    let normalized = normalize_quality_cases(raw_cases, solution_count)?;
    let case_candidates = minimal_active_id_rows(&normalized, solution_count);
    let model = StaticCoverModel::from_case_candidates(case_candidates, solution_count);
    let words = model.full.len();

    let greedy = greedy_cover(&model.full, &model.solution_coverage)?;
    let mut greedy_stable = greedy.clone();
    greedy_stable.sort_unstable();
    let mut cardinality = CardinalitySearch {
        covered_buffers: Vec::new(),
        branches_scratch: Vec::new(),
        nz_scratch: Vec::new(),
        model: &model,
        best_count: greedy.len(),
        best_selected: greedy_stable,
        best_depth_by_covered: FastMap::default(),
        searched_states: 0,
    };
    cardinality.run(&vec![0u64; words], &mut Vec::new());

    let mut best_search = BestSetSearch::<false> {
        covered_buffers: Vec::new(),
        branches_scratch: Vec::new(),
        nz_scratch: Vec::new(),
        selected_flags: vec![false; solution_count],
        sibling_excluded: Vec::new(),
        exclusion_trail: Vec::new(),
        model: &model,
        raw_cases: &normalized,
        solution_count,
        best_count: cardinality.best_count,
        completed: FastSet::default(),
        best_selected: None,
        best_quality: None,
        best_histogram: None,
        histogram_switch_after,
        quality_histogram: None,
        searched_states: 0,
        state_budget: None,
        budget_exceeded: false,
    };
    best_search.run(&vec![0u64; words], &mut Vec::new());

    let selected = best_search.best_selected.clone().or_else(|| {
        if greedy.len() == cardinality.best_count {
            let mut fallback = greedy;
            fallback.sort_unstable();
            Some(fallback)
        } else {
            None
        }
    })?;
    let quality = best_search.finish_quality(&selected);

    Some(MinimumCoverResult {
        selected,
        quality,
        searched_states: cardinality.searched_states + best_search.searched_states,
    })
}

pub fn exact_minimum_cover(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
) -> Option<MinimumCoverResult> {
    exact_minimum_cover_with_histogram_switch(
        raw_cases,
        solution_count,
        QUALITY_HISTOGRAM_SWITCH_COMPLETE_COVERS,
    )
}

fn exact_quality_cover_at_count_integrated_bounded_with_histogram_switch(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    exact_count: usize,
    seed_selected: &[u32],
    state_budget: Option<u64>,
    histogram_switch_after: u64,
    candidate_dominance: bool,
) -> Option<BoundedQualityResult> {
    exact_quality_cover_at_count_integrated_with_options(
        raw_cases,
        solution_count,
        exact_count,
        seed_selected,
        state_budget,
        histogram_switch_after,
        candidate_dominance,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn exact_quality_cover_at_count_integrated_with_options(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    exact_count: usize,
    seed_selected: &[u32],
    state_budget: Option<u64>,
    histogram_switch_after: u64,
    candidate_dominance: bool,
    partition_siblings: bool,
) -> Option<BoundedQualityResult> {
    if partition_siblings {
        integrated_with_options_impl::<true>(
            raw_cases,
            solution_count,
            exact_count,
            seed_selected,
            state_budget,
            histogram_switch_after,
            candidate_dominance,
        )
    } else {
        integrated_with_options_impl::<false>(
            raw_cases,
            solution_count,
            exact_count,
            seed_selected,
            state_budget,
            histogram_switch_after,
            candidate_dominance,
        )
    }
}

fn integrated_with_options_impl<const PARTITION: bool>(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    exact_count: usize,
    seed_selected: &[u32],
    state_budget: Option<u64>,
    histogram_switch_after: u64,
    candidate_dominance: bool,
) -> Option<BoundedQualityResult> {
    if raw_cases.is_empty() {
        let result = MinimumCoverResult {
            selected: Vec::new(),
            quality: Vec::new(),
            searched_states: 0,
        };
        return (exact_count == 0).then_some(BoundedQualityResult::Exact(result));
    }
    if solution_count == 0 || exact_count == 0 || seed_selected.len() != exact_count {
        return None;
    }

    let normalized = normalize_quality_cases(raw_cases, solution_count)?;
    let mut seed = seed_selected.to_vec();
    seed.sort_unstable();
    seed.dedup();
    if seed.len() != exact_count || seed.iter().any(|&id| id as usize >= solution_count) {
        return None;
    }

    let mut case_candidates = minimal_active_id_rows(&normalized, solution_count);
    // Validate seed on the full primary coverage before zeroing dominated candidates.
    let mut seed_flags = vec![false; solution_count];
    for &solution in &seed {
        seed_flags[solution as usize] = true;
    }
    if !case_candidates
        .iter()
        .all(|row| row.iter().any(|&id| seed_flags[id as usize]))
    {
        return None;
    }
    drop(seed_flags);

    if candidate_dominance {
        let words = case_candidates.len().div_ceil(64);
        let mut pre_coverage = FlatBitMatrix::new(solution_count, words);
        for (active_case, ids) in case_candidates.iter().enumerate() {
            for &solution in ids {
                pre_coverage.set_bit(solution as usize, active_case);
            }
        }
        let dominated = quality_candidate_dominance_mask(&normalized, solution_count, &pre_coverage);
        // Release the temporary dominance bit matrix before allocating StaticCoverModel.
        drop(pre_coverage);
        for row in &mut case_candidates {
            row.retain(|&solution| !dominated[solution as usize]);
            if row.is_empty() {
                return None;
            }
        }
    }

    // Build degree-sorted flat model AFTER dominance retain so degree order and
    // zeroed dominated candidates match historical choose_case & lower_bound exactly.
    let model = StaticCoverModel::from_case_candidates(case_candidates, solution_count);

    let seed_quality = quality_vector(&normalized, &seed, solution_count);
    let mut completed = FastSet::default();
    completed.insert(seed.clone());
    let mut search = BestSetSearch::<PARTITION> {
        covered_buffers: Vec::new(),
        branches_scratch: Vec::new(),
        nz_scratch: Vec::new(),
        selected_flags: vec![false; solution_count],
        sibling_excluded: if PARTITION {
            vec![false; solution_count]
        } else {
            Vec::new()
        },
        exclusion_trail: Vec::new(),
        model: &model,
        raw_cases: &normalized,
        solution_count,
        best_count: exact_count,
        completed,
        best_selected: Some(seed.clone()),
        best_quality: Some(seed_quality),
        best_histogram: None,
        histogram_switch_after,
        quality_histogram: None,
        searched_states: 0,
        state_budget,
        budget_exceeded: false,
    };
    search.run(&vec![0u64; model.full.len()], &mut Vec::new());
    debug_assert!(search.exclusion_trail.is_empty());
    debug_assert!(search.sibling_excluded.iter().all(|&v| !v));

    let selected = search.best_selected.clone().unwrap_or(seed);
    let quality = search.finish_quality(&selected);
    let result = MinimumCoverResult {
        selected,
        quality,
        searched_states: search.searched_states,
    };
    Some(if search.budget_exceeded {
        BoundedQualityResult::BudgetExceeded(result)
    } else {
        BoundedQualityResult::Exact(result)
    })
}

pub fn exact_quality_cover_at_count_integrated_bounded(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    exact_count: usize,
    seed_selected: &[u32],
    state_budget: Option<u64>,
) -> Option<BoundedQualityResult> {
    exact_quality_cover_at_count_integrated_bounded_with_histogram_switch(
        raw_cases,
        solution_count,
        exact_count,
        seed_selected,
        state_budget,
        QUALITY_HISTOGRAM_SWITCH_COMPLETE_COVERS,
        false,
    )
}

pub fn exact_quality_cover_at_count_integrated_partitioned_bounded(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    exact_count: usize,
    seed_selected: &[u32],
    state_budget: Option<u64>,
) -> Option<BoundedQualityResult> {
    exact_quality_cover_at_count_integrated_with_options(
        raw_cases,
        solution_count,
        exact_count,
        seed_selected,
        state_budget,
        QUALITY_HISTOGRAM_SWITCH_COMPLETE_COVERS,
        false,
        true,
    )
}

pub fn exact_quality_cover_at_count_integrated_dominance_bounded(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    exact_count: usize,
    seed_selected: &[u32],
    state_budget: Option<u64>,
) -> Option<BoundedQualityResult> {
    exact_quality_cover_at_count_integrated_bounded_with_histogram_switch(
        raw_cases,
        solution_count,
        exact_count,
        seed_selected,
        state_budget,
        QUALITY_HISTOGRAM_SWITCH_COMPLETE_COVERS,
        true,
    )
}

pub fn exact_quality_cover_at_count_integrated(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    exact_count: usize,
    seed_selected: &[u32],
) -> Option<MinimumCoverResult> {
    match exact_quality_cover_at_count_integrated_bounded(
        raw_cases,
        solution_count,
        exact_count,
        seed_selected,
        None,
    )? {
        BoundedQualityResult::Exact(result) => Some(result),
        BoundedQualityResult::BudgetExceeded(_) => unreachable!(),
    }
}

#[derive(Clone, Debug)]
struct QualityThresholdData {
    weights: Vec<u32>,
    max_group_weight: u32,
    group_cand_offsets: Vec<u32>,
    group_cand_ids: Vec<u32>,
    cand_group_offsets: Vec<u32>,
    cand_group_ids: Vec<u32>,
    candidate_group_bits: FlatBitMatrix,
    total_weight: u32,
}

impl QualityThresholdData {
    #[inline]
    fn group_candidates(&self, group: usize) -> &[u32] {
        let s = self.group_cand_offsets[group] as usize;
        let e = self.group_cand_offsets[group + 1] as usize;
        &self.group_cand_ids[s..e]
    }

    #[inline]
    fn candidate_groups(&self, solution: usize) -> &[u32] {
        let s = self.cand_group_offsets[solution] as usize;
        let e = self.cand_group_offsets[solution + 1] as usize;
        &self.cand_group_ids[s..e]
    }

    fn from_grouped(grouped: FastMap<Vec<u32>, u32>, solution_count: usize) -> Self {
        let mut entries: Vec<(Vec<u32>, u32)> = grouped.into_iter().collect();
        entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let group_count = entries.len();
        let group_words = group_count.div_ceil(64);
        let total_edges: usize = entries.iter().map(|(ids, _)| ids.len()).sum();
        let mut weights = Vec::with_capacity(group_count);
        let mut group_cand_offsets = Vec::with_capacity(group_count + 1);
        let mut group_cand_ids = Vec::with_capacity(total_edges);
        let mut cand_deg = vec![0u32; solution_count];
        let mut candidate_group_bits = FlatBitMatrix::new(solution_count, group_words);
        let mut total_weight = 0u32;
        let mut max_group_weight = 0u32;
        group_cand_offsets.push(0);
        for (group, (ids, weight)) in entries.into_iter().enumerate() {
            weights.push(weight);
            total_weight += weight;
            max_group_weight = max_group_weight.max(weight);
            for &id in &ids {
                cand_deg[id as usize] += 1;
                candidate_group_bits.set_bit(id as usize, group);
                group_cand_ids.push(id);
            }
            group_cand_offsets.push(group_cand_ids.len() as u32);
        }
        let mut cand_group_offsets = vec![0u32; solution_count + 1];
        let mut cand_write = vec![0u32; solution_count];
        let mut pos = 0u32;
        for id in 0..solution_count {
            cand_group_offsets[id] = pos;
            cand_write[id] = pos;
            pos += cand_deg[id];
        }
        cand_group_offsets[solution_count] = pos;
        let mut cand_group_ids = vec![0u32; total_edges];
        for group in 0..group_count {
            let s = group_cand_offsets[group] as usize;
            let e = group_cand_offsets[group + 1] as usize;
            for &id in &group_cand_ids[s..e] {
                let wp = cand_write[id as usize] as usize;
                cand_write[id as usize] += 1;
                cand_group_ids[wp] = group as u32;
            }
        }
        Self {
            weights,
            max_group_weight,
            group_cand_offsets,
            group_cand_ids,
            cand_group_offsets,
            cand_group_ids,
            candidate_group_bits,
            total_weight,
        }
    }

    #[cfg(test)]
    fn build(cases: &[Vec<(u32, u32)>], solution_count: usize, threshold: u32) -> Self {
        THRESHOLD_DATA_BUILDS.with(|count| count.set(count.get() + 1));
        let mut grouped: FastMap<Vec<u32>, u32> = FastMap::default();
        let mut scratch = Vec::new();
        for row in cases {
            scratch.clear();
            scratch.extend(
                row.iter()
                    .filter_map(|&(id, quality)| (quality >= threshold).then_some(id)),
            );
            scratch.sort_unstable();
            scratch.dedup();
            if let Some(count) = grouped.get_mut(&scratch) {
                *count += 1;
            } else {
                grouped.insert(scratch.clone(), 1);
            }
        }
        Self::from_grouped(grouped, solution_count)
    }

    fn build_weighted(
        weighted_rows: &[(Vec<(u32, u32)>, u32)],
        solution_count: usize,
        threshold: u32,
    ) -> Self {
        #[cfg(test)]
        THRESHOLD_DATA_BUILDS.with(|count| count.set(count.get() + 1));
        let mut grouped: FastMap<Vec<u32>, u32> = FastMap::default();
        grouped.reserve(weighted_rows.len());
        let mut scratch = Vec::new();
        for (row, weight) in weighted_rows {
            // `row` comes from `normalized`, so IDs are already sorted and unique.
            scratch.clear();
            scratch.extend(
                row.iter()
                    .filter_map(|&(id, quality)| (quality >= threshold).then_some(id)),
            );
            if let Some(count) = grouped.get_mut(&scratch) {
                *count += *weight;
            } else {
                grouped.insert(scratch.clone(), *weight);
            }
        }
        Self::from_grouped(grouped, solution_count)
    }
}

fn compress_weighted_rows(normalized: &[Vec<(u32, u32)>]) -> Vec<(Vec<(u32, u32)>, u32)> {
    let mut map: FastMap<&[(u32, u32)], usize> = FastMap::default();
    map.reserve(normalized.len());
    let mut out: Vec<(Vec<(u32, u32)>, u32)> = Vec::with_capacity(normalized.len());
    for row in normalized {
        if let Some(&idx) = map.get(row.as_slice()) {
            out[idx].1 += 1;
        } else {
            let idx = out.len();
            map.insert(row.as_slice(), idx);
            out.push((row.clone(), 1));
        }
    }
    out
}

#[cfg(test)]
std::thread_local! {
    static THRESHOLD_DATA_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Debug)]
struct ActiveGroupView {
    offsets: Vec<u32>,
    ids: Vec<u32>,
}

impl ActiveGroupView {
    fn build(data: &QualityThresholdData, active_candidate: &[bool]) -> Self {
        let group_count = data.weights.len();
        let mut offsets = Vec::with_capacity(group_count + 1);
        let mut ids = Vec::with_capacity(data.group_cand_ids.len());
        offsets.push(0);
        for group in 0..group_count {
            for &c in data.group_candidates(group) {
                if active_candidate[c as usize] {
                    ids.push(c);
                }
            }
            offsets.push(ids.len() as u32);
        }
        Self { offsets, ids }
    }

    #[inline]
    fn group_candidates(&self, group: usize) -> &[u32] {
        let s = self.offsets[group] as usize;
        let e = self.offsets[group + 1] as usize;
        &self.ids[s..e]
    }
}

#[derive(Clone, Copy, Debug)]
struct GroupCount {
    cover: u32,
    avail: u32,
}

#[derive(Clone, Debug)]
struct QualityThresholdState {
    counts: Vec<GroupCount>,
    gains: Vec<u32>,
    uncovered_group_bits: Vec<u64>,
    unit_uncovered_bits: Vec<u64>,
    good: u32,
    dead_bad: u32,
}

impl QualityThresholdState {
    #[cfg(test)]
    fn new(data: &QualityThresholdData, solution_count: usize) -> Self {
        let group_count = data.weights.len();
        let group_words = group_count.div_ceil(64);
        let mut gains = vec![0u32; solution_count];
        let mut counts = Vec::with_capacity(group_count);
        let mut uncovered_group_bits = vec![0u64; group_words];
        let mut unit_uncovered_bits = vec![0u64; group_words];
        let mut dead_bad = 0u32;
        for group in 0..group_count {
            let candidates = data.group_candidates(group);
            set_bit(&mut uncovered_group_bits, group);
            counts.push(GroupCount {
                cover: 0,
                avail: candidates.len() as u32,
            });
            if candidates.is_empty() {
                dead_bad += data.weights[group];
            } else if candidates.len() == 1 {
                set_bit(&mut unit_uncovered_bits, group);
            }
            let weight = data.weights[group];
            for &candidate in candidates {
                gains[candidate as usize] += weight;
            }
        }
        Self {
            counts,
            gains,
            uncovered_group_bits,
            unit_uncovered_bits,
            good: 0,
            dead_bad,
        }
    }

    fn new_for_active(
        data: &QualityThresholdData,
        view: &ActiveGroupView,
        solution_count: usize,
    ) -> Self {
        let group_count = data.weights.len();
        let group_words = group_count.div_ceil(64);
        let mut gains = vec![0u32; solution_count];
        let mut counts = Vec::with_capacity(group_count);
        let mut uncovered_group_bits = vec![0u64; group_words];
        let mut unit_uncovered_bits = vec![0u64; group_words];
        let mut dead_bad = 0u32;
        for group in 0..group_count {
            let candidates = view.group_candidates(group);
            set_bit(&mut uncovered_group_bits, group);
            counts.push(GroupCount {
                cover: 0,
                avail: candidates.len() as u32,
            });
            if candidates.is_empty() {
                dead_bad += data.weights[group];
            } else if candidates.len() == 1 {
                set_bit(&mut unit_uncovered_bits, group);
            }
            let weight = data.weights[group];
            for &candidate in candidates {
                gains[candidate as usize] += weight;
            }
        }
        Self {
            counts,
            gains,
            uncovered_group_bits,
            unit_uncovered_bits,
            good: 0,
            dead_bad,
        }
    }

    fn disable_candidate(&mut self, data: &QualityThresholdData, solution: usize) {
        for &group in data.candidate_groups(solution) {
            let group = group as usize;
            let gc = &mut self.counts[group];
            let avail = gc.avail;
            debug_assert!(avail > 0);
            if gc.cover == 0 {
                if avail == 1 {
                    self.dead_bad += data.weights[group];
                    clear_bit(&mut self.unit_uncovered_bits, group);
                } else if avail == 2 {
                    set_bit(&mut self.unit_uncovered_bits, group);
                }
            }
            gc.avail = avail - 1;
        }
    }

    fn enable_candidate(&mut self, data: &QualityThresholdData, solution: usize) {
        for &group in data.candidate_groups(solution) {
            let group = group as usize;
            let gc = &mut self.counts[group];
            let avail = gc.avail;
            if gc.cover == 0 {
                if avail == 0 {
                    self.dead_bad -= data.weights[group];
                    set_bit(&mut self.unit_uncovered_bits, group);
                } else if avail == 1 {
                    clear_bit(&mut self.unit_uncovered_bits, group);
                }
            }
            gc.avail = avail + 1;
        }
    }

    #[cfg(test)]
    fn add(&mut self, data: &QualityThresholdData, solution: usize) {
        for &group in data.candidate_groups(solution) {
            let group = group as usize;
            let gc = &mut self.counts[group];
            debug_assert!(gc.avail > 0);
            gc.avail -= 1;
            if gc.cover == 0 {
                let weight = data.weights[group];
                clear_bit(&mut self.uncovered_group_bits, group);
                clear_bit(&mut self.unit_uncovered_bits, group);
                self.good += weight;
                for &candidate in data.group_candidates(group) {
                    self.gains[candidate as usize] -= weight;
                }
            }
            gc.cover += 1;
        }
    }

    #[cfg(test)]
    fn remove(&mut self, data: &QualityThresholdData, solution: usize) {
        for &group in data.candidate_groups(solution) {
            let group = group as usize;
            let gc = &mut self.counts[group];
            gc.cover -= 1;
            let new_avail = gc.avail + 1;
            gc.avail = new_avail;
            if gc.cover == 0 {
                let weight = data.weights[group];
                set_bit(&mut self.uncovered_group_bits, group);
                self.good -= weight;
                for &candidate in data.group_candidates(group) {
                    self.gains[candidate as usize] += weight;
                }
                if new_avail == 1 {
                    set_bit(&mut self.unit_uncovered_bits, group);
                }
            }
        }
    }

    // Single-pass fused disable + cover increment updating only active candidates.
    fn add_active(
        &mut self,
        data: &QualityThresholdData,
        view: &ActiveGroupView,
        solution: usize,
    ) {
        for &group in data.candidate_groups(solution) {
            let group = group as usize;
            let gc = &mut self.counts[group];
            debug_assert!(gc.avail > 0);
            gc.avail -= 1;
            if gc.cover == 0 {
                let weight = data.weights[group];
                clear_bit(&mut self.uncovered_group_bits, group);
                clear_bit(&mut self.unit_uncovered_bits, group);
                self.good += weight;
                for &candidate in view.group_candidates(group) {
                    self.gains[candidate as usize] -= weight;
                }
            }
            gc.cover += 1;
        }
    }

    fn remove_active(
        &mut self,
        data: &QualityThresholdData,
        view: &ActiveGroupView,
        solution: usize,
    ) {
        for &group in data.candidate_groups(solution) {
            let group = group as usize;
            let gc = &mut self.counts[group];
            gc.cover -= 1;
            let new_avail = gc.avail + 1;
            gc.avail = new_avail;
            if gc.cover == 0 {
                let weight = data.weights[group];
                set_bit(&mut self.uncovered_group_bits, group);
                self.good -= weight;
                for &candidate in view.group_candidates(group) {
                    self.gains[candidate as usize] += weight;
                }
                if new_avail == 1 {
                    set_bit(&mut self.unit_uncovered_bits, group);
                }
            }
        }
    }
}

#[inline]
fn words_subset(a: &[u64], b: &[u64]) -> bool {
    a.iter().zip(b).all(|(&a, &b)| a & !b == 0)
}

fn quality_candidate_dominance_mask(
    normalized: &[Vec<(u32, u32)>],
    solution_count: usize,
    solution_coverage: &FlatBitMatrix,
) -> Vec<bool> {
    let case_count = normalized.len();
    let mut quality = vec![0u32; solution_count.saturating_mul(case_count)];
    for (case, row) in normalized.iter().enumerate() {
        for &(solution, score) in row {
            quality[solution as usize * case_count + case] = score;
        }
    }
    let popcounts: Vec<u32> = (0..solution_count)
        .map(|s| solution_coverage.popcount(s))
        .collect();

    let mut dominated = vec![false; solution_count];
    for y in 0..solution_count {
        let py = popcounts[y];
        let y_cov = solution_coverage.row(y);
        let yq = &quality[y * case_count..(y + 1) * case_count];
        for x in 0..y {
            if dominated[x] || popcounts[x] < py {
                continue;
            }
            if !words_subset(y_cov, solution_coverage.row(x)) {
                continue;
            }
            let xq = &quality[x * case_count..(x + 1) * case_count];
            if xq.iter().zip(yq).all(|(qx, qy)| qx >= qy) {
                dominated[y] = true;
                break;
            }
        }
    }
    dominated
}

fn normalize_quality_cases(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
) -> Option<Vec<Vec<(u32, u32)>>> {
    let mut normalized = Vec::with_capacity(raw_cases.len());
    for case in raw_cases {
        if case.is_empty() {
            return None;
        }
        let mut strictly_sorted = true;
        let mut prev = 0u32;
        for (i, &(solution, _)) in case.iter().enumerate() {
            if solution as usize >= solution_count {
                return None;
            }
            if i > 0 && solution <= prev {
                strictly_sorted = false;
            }
            prev = solution;
        }
        if strictly_sorted {
            normalized.push(case.clone());
            continue;
        }
        let mut rows = case.clone();
        rows.sort_unstable_by_key(|row| row.0);
        let mut write = 0usize;
        for read in 0..rows.len() {
            let (solution, quality) = rows[read];
            if write > 0 && rows[write - 1].0 == solution {
                if quality > rows[write - 1].1 {
                    rows[write - 1].1 = quality;
                }
            } else {
                rows[write] = (solution, quality);
                write += 1;
            }
        }
        rows.truncate(write);
        normalized.push(rows);
    }
    Some(normalized)
}

fn full_primary_coverage(
    cases: &[Vec<(u32, u32)>],
    solution_count: usize,
) -> (FlatBitMatrix, Vec<u32>, Vec<usize>) {
    let words = cases.len().div_ceil(64);
    let mut coverage = FlatBitMatrix::new(solution_count, words);
    let mut popcount = vec![0u32; solution_count];
    let mut best_case = vec![usize::MAX; solution_count];
    let mut best_len = vec![usize::MAX; solution_count];
    for (case, row) in cases.iter().enumerate() {
        let rlen = row.len();
        for &(solution, _) in row {
            let s = solution as usize;
            coverage.set_bit(s, case);
            popcount[s] += 1;
            if rlen < best_len[s] {
                best_len[s] = rlen;
                best_case[s] = case;
            }
        }
    }
    (coverage, popcount, best_case)
}

// Bound precomputed primary-dominator pairs (~512 KiB max) so single-row or
// dense-equivalence matrices never allocate O(S^2) pair lists and instead fall
// back to the on-demand first-dominator scan.
const PRIMARY_DOMINATOR_PAIR_BUDGET: usize = 131_072;

struct PrimaryDominators {
    offsets: Vec<u32>,
    // Packed as `(b as u32) | ((primary_strict as u32) << 31)`.
    entries: Vec<u32>,
}

impl PrimaryDominators {
    #[inline]
    fn slice(&self, a: usize) -> &[u32] {
        let s = self.offsets[a] as usize;
        let e = self.offsets[a + 1] as usize;
        &self.entries[s..e]
    }
}

fn try_compute_primary_dominators(
    cases: &[Vec<(u32, u32)>],
    primary_coverage: &FlatBitMatrix,
    primary_popcount: &[u32],
    best_case_for_sol: &[usize],
) -> Option<PrimaryDominators> {
    let solution_count = primary_coverage.rows;
    let mut offsets = Vec::with_capacity(solution_count + 1);
    let mut entries = Vec::new();
    offsets.push(0);
    for a in 0..solution_count {
        let pa = primary_popcount[a];
        if pa != 0 {
            let a_cov = primary_coverage.row(a);
            let pivot = best_case_for_sol[a];
            for &(b_raw, _) in &cases[pivot] {
                let b = b_raw as usize;
                if a == b || primary_popcount[b] < pa {
                    continue;
                }
                if words_subset(a_cov, primary_coverage.row(b)) {
                    if entries.len() >= PRIMARY_DOMINATOR_PAIR_BUDGET {
                        return None;
                    }
                    let strict_bit = u32::from(pa != primary_popcount[b]) << 31;
                    entries.push(b_raw | strict_bit);
                }
            }
        }
        offsets.push(entries.len() as u32);
    }
    Some(PrimaryDominators { offsets, entries })
}

#[allow(clippy::too_many_arguments)]
fn threshold_static_active_candidates(
    cases: &[Vec<(u32, u32)>],
    primary_coverage: Option<&FlatBitMatrix>,
    primary_popcount: &[u32],
    best_case_for_sol: Option<&[usize]>,
    primary_dominators: Option<&PrimaryDominators>,
    threshold_data: &[QualityThresholdData],
    through: usize,
    stable_tie: bool,
) -> Vec<bool> {
    let solution_count = primary_popcount.len();
    let mut active = vec![true; solution_count];
    if let Some(doms) = primary_dominators {
        for a in 0..solution_count {
            if primary_popcount[a] == 0 {
                active[a] = false;
                continue;
            }
            for &packed in doms.slice(a) {
                let b = (packed & 0x7fff_ffff) as usize;
                if stable_tie && b >= a {
                    continue;
                }
                let mut dominates = true;
                let mut strict = (packed >> 31) != 0;
                for data in &threshold_data[..=through] {
                    let a_bits = data.candidate_group_bits.row(a);
                    let b_bits = data.candidate_group_bits.row(b);
                    if !words_subset(a_bits, b_bits) {
                        dominates = false;
                        break;
                    }
                    strict |= a_bits != b_bits;
                }
                if dominates && ((!stable_tie && strict) || b < a) {
                    active[a] = false;
                    break;
                }
            }
        }
        return active;
    }

    let primary_coverage = primary_coverage.expect("on-demand dominance requires primary_coverage");
    let best_case_for_sol =
        best_case_for_sol.expect("on-demand dominance requires best_case_for_sol");
    for a in 0..solution_count {
        let pa = primary_popcount[a];
        if pa == 0 {
            active[a] = false;
            continue;
        }
        let a_cov = primary_coverage.row(a);
        let pivot = best_case_for_sol[a];
        for &(b_raw, _) in &cases[pivot] {
            let b = b_raw as usize;
            if a == b || primary_popcount[b] < pa {
                continue;
            }
            if stable_tie && b >= a {
                continue;
            }
            let b_cov = primary_coverage.row(b);
            if !words_subset(a_cov, b_cov) {
                continue;
            }
            let mut dominates = true;
            let mut strict = pa != primary_popcount[b];
            for data in &threshold_data[..=through] {
                let a_bits = data.candidate_group_bits.row(a);
                let b_bits = data.candidate_group_bits.row(b);
                if !words_subset(a_bits, b_bits) {
                    dominates = false;
                    break;
                }
                strict |= a_bits != b_bits;
            }
            if dominates && ((!stable_tie && strict) || b < a) {
                active[a] = false;
                break;
            }
        }
    }
    active
}

struct ThresholdPrimaryKernel {
    full: Vec<u64>,
    base_case_candidates: Vec<Vec<u32>>,
    solution_coverage: FlatBitMatrix,
    candidates_by_size: Vec<(u32, u32)>,
    sol_to_cases: Vec<Vec<u32>>,
}

fn kernelize_primary_for_candidates(
    cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    active_candidate: &[bool],
) -> Option<ThresholdPrimaryKernel> {
    let mut rows: Vec<Vec<u32>> = Vec::with_capacity(cases.len());
    for row in cases {
        let ids: Vec<u32> = row
            .iter()
            .filter_map(|&(id, _)| active_candidate[id as usize].then_some(id))
            .collect();
        if ids.is_empty() {
            return None;
        }
        rows.push(ids);
    }

    let kept = minimal_row_indices_u32(&rows, solution_count);
    let words = kept.len().div_ceil(64);
    let mut full = vec![u64::MAX; words];
    if let Some(last) = full.last_mut() {
        let rem = kept.len() & 63;
        if rem != 0 {
            *last = (1u64 << rem) - 1;
        }
    }
    let mut base_case_candidates = Vec::with_capacity(kept.len());
    let mut solution_coverage = FlatBitMatrix::new(solution_count, words);
    let mut sol_to_cases = vec![Vec::<u32>::new(); solution_count];
    let mut sizes = vec![0u32; solution_count];
    for (active_case_index, case) in kept.into_iter().enumerate() {
        for &solution in &rows[case] {
            let s = solution as usize;
            solution_coverage.set_bit(s, active_case_index);
            sol_to_cases[s].push(active_case_index as u32);
            sizes[s] += 1;
        }
        base_case_candidates.push(std::mem::take(&mut rows[case]));
    }
    let mut candidates_by_size: Vec<(u32, u32)> = sizes
        .into_iter()
        .enumerate()
        .filter_map(|(id, sz)| (sz > 0).then_some((id as u32, sz)))
        .collect();
    candidates_by_size.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Some(ThresholdPrimaryKernel {
        full,
        base_case_candidates,
        solution_coverage,
        candidates_by_size,
        sol_to_cases,
    })
}

#[inline]
fn available_candidate(id: usize, selected: &[bool], excluded: &[bool]) -> bool {
    !selected[id] && !excluded[id]
}

#[inline]
fn choose_available_case_fast(
    uncovered: &[u64],
    nz_words: &[usize],
    case_available_count: &[u32],
) -> Option<(usize, usize)> {
    let mut best = None;
    let mut best_count = usize::MAX;
    for &w in nz_words {
        let mut bits = uncovered[w];
        let base = w * 64;
        while bits != 0 {
            let case = base + bits.trailing_zeros() as usize;
            bits &= bits - 1;
            let count = case_available_count[case] as usize;
            if count < best_count {
                best = Some(case);
                best_count = count;
                if count <= 1 {
                    return Some((case, count));
                }
            }
        }
    }
    best.map(|case| (case, best_count))
}

#[inline]
fn top_available_gain_sum_and_max(
    gains: &[u32],
    active_ids: &[usize],
    selected: &[bool],
    excluded: &[bool],
    slots: usize,
) -> (u32, u32) {
    if slots == 0 {
        return (0, 0);
    }
    if slots == 1 {
        let mut best = 0u32;
        for &id in active_ids {
            let value = gains[id];
            if value > best && available_candidate(id, selected, excluded) {
                best = value;
            }
        }
        return (best, best);
    }
    if slots == 2 {
        let mut t0 = 0u32;
        let mut t1 = 0u32;
        for &id in active_ids {
            let value = gains[id];
            if value > t1 && available_candidate(id, selected, excluded) {
                if value > t0 {
                    t1 = t0;
                    t0 = value;
                } else {
                    t1 = value;
                }
            }
        }
        return (t0 + t1, t0);
    }
    if slots <= 8 {
        let mut top = [0u32; 8];
        let last = slots - 1;
        for &id in active_ids {
            let value = gains[id];
            if value <= top[last] || !available_candidate(id, selected, excluded) {
                continue;
            }
            let mut at = last;
            while at > 0 && value > top[at - 1] {
                top[at] = top[at - 1];
                at -= 1;
            }
            top[at] = value;
        }
        let mut sum = 0u32;
        for &v in &top[..slots] {
            sum += v;
        }
        return (sum, top[0]);
    }
    if slots <= 64 {
        let mut top = [0u32; 64];
        let last = slots - 1;
        for &id in active_ids {
            let value = gains[id];
            if value <= top[last] || !available_candidate(id, selected, excluded) {
                continue;
            }
            let mut at = last;
            while at > 0 && value > top[at - 1] {
                top[at] = top[at - 1];
                at -= 1;
            }
            top[at] = value;
        }
        let sum: u32 = top[..slots].iter().sum();
        (sum, top[0])
    } else {
        let mut sum = 0u32;
        let mut best = 0u32;
        for &id in active_ids {
            if available_candidate(id, selected, excluded) {
                let gain = gains[id];
                sum = sum.saturating_add(gain);
                best = best.max(gain);
            }
        }
        (sum, best)
    }
}

#[inline]
fn pair_overlap_weight_bounded(
    data: &QualityThresholdData,
    state: &QualityThresholdState,
    a: usize,
    b: usize,
    max_overlap: u32,
) -> Option<u32> {
    let a_bits = data.candidate_group_bits.row(a);
    let b_bits = data.candidate_group_bits.row(b);
    let u_bits = &state.uncovered_group_bits;
    let mut overlap = 0u32;
    for (w, ((&ab, &bb), &ub)) in a_bits.iter().zip(b_bits).zip(u_bits).enumerate() {
        let mut common = ab & bb & ub;
        let base = w * 64;
        while common != 0 {
            let g = base + common.trailing_zeros() as usize;
            common &= common - 1;
            overlap += data.weights[g];
            if overlap > max_overlap {
                return None;
            }
        }
    }
    Some(overlap)
}

#[allow(clippy::too_many_arguments)]
fn exact_pair_gain_bound(
    data: &QualityThresholdData,
    state: &QualityThresholdState,
    active_ids: &[usize],
    selected: &[bool],
    excluded: &[bool],
    single: u32,
    min_needed_pair: u32,
    early_target: u32,
    scratch: &mut Vec<(u32, u32)>,
) -> u32 {
    if single >= early_target {
        return single;
    }
    let min_cand_gain = min_needed_pair.saturating_sub(single).max(1);
    scratch.clear();
    for &id in active_ids {
        let g = state.gains[id];
        if g >= min_cand_gain && available_candidate(id, selected, excluded) {
            scratch.push((id as u32, g));
        }
    }
    if scratch.len() < 2 {
        return single;
    }
    scratch.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut best = single;
    let len = scratch.len();
    for i in 0..len - 1 {
        let (a_u32, ga) = scratch[i];
        if ga.saturating_add(scratch[i + 1].1) <= best {
            break;
        }
        let a = a_u32 as usize;
        for &(b_u32, gb) in &scratch[i + 1..] {
            let sum = ga.saturating_add(gb);
            if sum <= best {
                break;
            }
            let max_overlap = sum - best - 1;
            if let Some(overlap) =
                pair_overlap_weight_bounded(data, state, a, b_u32 as usize, max_overlap)
            {
                let val = sum - overlap;
                if val > best {
                    best = val;
                    if best >= early_target {
                        return best;
                    }
                }
            }
        }
    }
    best
}

struct DynamicDominanceContext<'a> {
    branches: &'a [(u32, u32, u32)],
    uncovered: &'a [u64],
    nz_words: &'a [usize],
    solution_coverage: &'a FlatBitMatrix,
    threshold_data: &'a [QualityThresholdData],
    states: &'a [QualityThresholdState],
    selected: &'a [bool],
    excluded: &'a [bool],
    stable_tie: bool,
}

fn dynamic_branch_dominated(
    a: usize,
    a_qg: u32,
    a_pg: u32,
    context: &DynamicDominanceContext<'_>,
) -> bool {
    let a_cov = context.solution_coverage.row(a);
    // `branches` is sorted descending by (qg, pg, id asc). Any dominator `b`
    // must satisfy b_qg >= a_qg and b_pg >= a_pg, so we can stop as soon as
    // b_qg drops below a_qg (or b_qg == a_qg && b_pg < a_pg).
    'candidate: for &(b_raw, b_qg, b_pg) in context.branches {
        if b_qg < a_qg {
            break;
        }
        if b_pg < a_pg {
            if b_qg == a_qg {
                break;
            }
            continue;
        }
        let b = b_raw as usize;
        if b == a || !available_candidate(b, context.selected, context.excluded) {
            continue;
        }
        if context.stable_tie && b >= a {
            continue;
        }
        let b_cov = context.solution_coverage.row(b);
        let mut strict = b_pg > a_pg || b_qg > a_qg;
        for &w in context.nz_words {
            let u = context.uncovered[w];
            let a_need = a_cov[w] & u;
            let b_need = b_cov[w] & u;
            if a_need & !b_need != 0 {
                continue 'candidate;
            }
            strict |= b_need & !a_need != 0;
        }
        for (data, state) in context.threshold_data.iter().zip(context.states) {
            let a_bits = data.candidate_group_bits.row(a);
            let b_bits = data.candidate_group_bits.row(b);
            let u_bits = &state.uncovered_group_bits;
            for ((&ab, &bb), &ub) in a_bits.iter().zip(b_bits).zip(u_bits) {
                let a_unc = ab & ub;
                let b_unc = bb & ub;
                if a_unc & !b_unc != 0 {
                    continue 'candidate;
                }
                strict |= b_unc & !a_unc != 0;
            }
        }
        if strict || b < a {
            return true;
        }
    }
    false
}

#[cfg(test)]
fn threshold_count_for_selected(
    cases: &[Vec<(u32, u32)>],
    selected: &[u32],
    threshold: u32,
    solution_count: usize,
) -> u32 {
    let mut chosen = vec![false; solution_count];
    for &id in selected {
        chosen[id as usize] = true;
    }
    cases
        .iter()
        .filter(|case| {
            case.iter()
                .any(|&(id, q)| q >= threshold && chosen[id as usize])
        })
        .count() as u32
}

fn threshold_count_for_selected_weighted(
    weighted_rows: &[(Vec<(u32, u32)>, u32)],
    selected: &[u32],
    threshold: u32,
    solution_count: usize,
) -> u32 {
    let mut chosen = vec![false; solution_count];
    for &id in selected {
        chosen[id as usize] = true;
    }
    let mut total = 0u32;
    for (case, weight) in weighted_rows {
        if case
            .iter()
            .any(|&(id, q)| q >= threshold && chosen[id as usize])
        {
            total += *weight;
        }
    }
    total
}

fn optimistic_lex_completion_into(
    selected_ids: &[u32],
    active_ids: &[usize],
    selected: &[bool],
    excluded: &[bool],
    exact_count: usize,
    out: &mut Vec<u32>,
) -> bool {
    out.clear();
    out.extend_from_slice(selected_ids);
    for &id in active_ids {
        if out.len() >= exact_count {
            break;
        }
        if available_candidate(id, selected, excluded) {
            out.push(id as u32);
        }
    }
    if out.len() != exact_count {
        return false;
    }
    out.sort_unstable();
    true
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BoundedQualityResult {
    Exact(MinimumCoverResult),
    BudgetExceeded(MinimumCoverResult),
}

struct SequentialThresholdSearch<'a, const CURRENT_PROPAGATION: bool, const ROOT_FORCED: bool> {
    covered_buffers: Vec<Vec<u64>>,
    nz_buffers: Vec<Vec<usize>>,
    branches_scratch: Vec<(u32, u32, u32)>,
    excluded_scratch: Vec<usize>,
    pair_scratch: Vec<(u32, u32)>,
    lex_scratch: Vec<u32>,
    full: &'a [u64],
    case_candidates: &'a [Vec<u32>],
    solution_coverage: &'a FlatBitMatrix,
    candidates_by_size: &'a [(u32, u32)],
    sol_to_cases: &'a [Vec<u32>],
    active_ids: Vec<usize>,
    case_available_count: Vec<u32>,
    threshold_data: &'a [QualityThresholdData],
    active_views: &'a [ActiveGroupView],
    prior_targets: &'a [u32],
    current_index: usize,
    exact_count: usize,
    stable_tie: bool,
    best_current: u32,
    best_selected: Vec<u32>,
    selected_flags: Vec<bool>,
    excluded: Vec<bool>,
    selected_ids: Vec<u32>,
    states: Vec<QualityThresholdState>,
    searched_states: u64,
    state_budget: Option<u64>,
    budget_exceeded: bool,
}

impl<const CURRENT_PROPAGATION: bool, const ROOT_FORCED: bool>
    SequentialThresholdSearch<'_, CURRENT_PROPAGATION, ROOT_FORCED>
{
    fn add_solution(&mut self, solution: usize) {
        self.selected_flags[solution] = true;
        self.selected_ids.push(solution as u32);
        for &c in &self.sol_to_cases[solution] {
            self.case_available_count[c as usize] -= 1;
        }
        for ((data, view), state) in self
            .threshold_data
            .iter()
            .zip(self.active_views)
            .zip(&mut self.states)
        {
            state.add_active(data, view, solution);
        }
        #[cfg(test)]
        self.assert_state();
    }

    fn remove_solution(&mut self, solution: usize) {
        for ((data, view), state) in self
            .threshold_data
            .iter()
            .zip(self.active_views)
            .zip(&mut self.states)
        {
            state.remove_active(data, view, solution);
        }
        for &c in &self.sol_to_cases[solution] {
            self.case_available_count[c as usize] += 1;
        }
        self.selected_ids.pop();
        self.selected_flags[solution] = false;
        #[cfg(test)]
        self.assert_state();
    }

    fn exclude_solution(&mut self, solution: usize) {
        debug_assert!(!self.excluded[solution]);
        self.excluded[solution] = true;
        for &c in &self.sol_to_cases[solution] {
            self.case_available_count[c as usize] -= 1;
        }
        for (data, state) in self.threshold_data.iter().zip(&mut self.states) {
            state.disable_candidate(data, solution);
        }
        #[cfg(test)]
        self.assert_state();
    }

    fn include_solution(&mut self, solution: usize) {
        debug_assert!(self.excluded[solution]);
        for (data, state) in self.threshold_data.iter().zip(&mut self.states) {
            state.enable_candidate(data, solution);
        }
        for &c in &self.sol_to_cases[solution] {
            self.case_available_count[c as usize] += 1;
        }
        self.excluded[solution] = false;
        #[cfg(test)]
        self.assert_state();
    }

    fn prior_possible(&mut self, slots: usize) -> bool {
        for index in 0..self.current_index {
            let target = self.prior_targets[index];
            let good = self.states[index].good;
            if good >= target {
                continue;
            }
            if slots == 0 {
                return false;
            }
            let needed = target - good;
            let data = &self.threshold_data[index];
            let state = &self.states[index];
            let reachable_bad = data
                .total_weight
                .saturating_sub(good)
                .saturating_sub(state.dead_bad);
            if reachable_bad < needed {
                return false;
            }
            let (simple, single) = top_available_gain_sum_and_max(
                &state.gains,
                &self.active_ids,
                &self.selected_flags,
                &self.excluded,
                slots,
            );
            if simple < needed {
                return false;
            }
            if (2..=4).contains(&slots) {
                let odd_bonus = (slots % 2) as u32 * single;
                let pair_target = needed.saturating_sub(odd_bonus).div_ceil((slots / 2) as u32);
                if single < pair_target {
                    let pair = exact_pair_gain_bound(
                        data,
                        state,
                        &self.active_ids,
                        &self.selected_flags,
                        &self.excluded,
                        single,
                        pair_target,
                        pair_target,
                        &mut self.pair_scratch,
                    );
                    let pair_sum = (slots / 2) as u32 * pair + odd_bonus;
                    if pair_sum < needed {
                        return false;
                    }
                }
            }
        }
        true
    }

    // Returns (can_improve_or_tie, upper_equals_best_current).
    fn check_current_bound(&mut self, slots: usize) -> (bool, bool) {
        let data = &self.threshold_data[self.current_index];
        let state = &self.states[self.current_index];
        let good = state.good;
        let strict_target = self.best_current.saturating_add(1);
        if good >= strict_target {
            return (true, false);
        }
        if slots == 0 {
            if good < self.best_current || (!self.stable_tie && good == self.best_current) {
                return (false, false);
            }
            return (true, good == self.best_current);
        }
        let min_target = if self.stable_tie {
            self.best_current
        } else {
            strict_target
        };
        let reachable_bad = data
            .total_weight
            .saturating_sub(good)
            .saturating_sub(state.dead_bad);
        let max_by_bad = good.saturating_add(reachable_bad);
        if max_by_bad < min_target {
            return (false, false);
        }
        let (simple_raw, single) = top_available_gain_sum_and_max(
            &state.gains,
            &self.active_ids,
            &self.selected_flags,
            &self.excluded,
            slots,
        );
        let simple_upper = good.saturating_add(simple_raw.min(reachable_bad));
        if simple_upper < min_target {
            return (false, false);
        }
        let mut upper = simple_upper;
        if (2..=4).contains(&slots) {
            let need_strict = strict_target.saturating_sub(good);
            let odd_bonus = (slots % 2) as u32 * single;
            let pair_target = need_strict
                .saturating_sub(odd_bonus)
                .div_ceil((slots / 2) as u32);
            let pair = if single >= pair_target {
                single
            } else {
                let min_needed_pair = if self.stable_tie {
                    min_target
                        .saturating_sub(good)
                        .saturating_sub(odd_bonus)
                        .div_ceil((slots / 2) as u32)
                } else {
                    pair_target
                };
                exact_pair_gain_bound(
                    data,
                    state,
                    &self.active_ids,
                    &self.selected_flags,
                    &self.excluded,
                    single,
                    min_needed_pair,
                    pair_target,
                    &mut self.pair_scratch,
                )
            };
            let pair_gain = ((slots / 2) as u32 * pair + odd_bonus).min(reachable_bad);
            upper = upper.min(good.saturating_add(pair_gain));
        }
        if upper < min_target {
            return (false, false);
        }
        (true, upper == self.best_current)
    }

    fn current_target(&self) -> u32 {
        if self.stable_tie {
            self.best_current
        } else {
            self.best_current.saturating_add(1)
        }
    }

    fn charge(&mut self) -> bool {
        if self.budget_exceeded {
            return false;
        }
        if let Some(limit) = self.state_budget
            && self.searched_states >= limit
        {
            self.budget_exceeded = true;
            return false;
        }
        self.searched_states += 1;
        true
    }

    fn start(&mut self, forced: &[u32]) {
        let mut covered = vec![0; self.full.len()];
        for &id in forced {
            if !self.charge() {
                break;
            }
            self.add_solution(id as usize);
            or_into(&mut covered, self.solution_coverage.row(id as usize));
        }
        if !self.budget_exceeded {
            self.run(&covered);
        }
        while let Some(&id) = self.selected_ids.last() {
            self.remove_solution(id as usize);
        }
    }

    fn propagate_current(
        &mut self,
        initial_covered: &[u64],
        next_buf: &mut Option<Vec<u64>>,
    ) -> bool {
        loop {
            let data = &self.threshold_data[self.current_index];
            let state = &self.states[self.current_index];
            let Some(allowed_bad) = data.total_weight.checked_sub(self.current_target()) else {
                return false;
            };
            let Some(slack) = allowed_bad.checked_sub(state.dead_bad) else {
                return false;
            };
            if slack >= data.max_group_weight {
                return true;
            }
            let mut forced = None;
            'scan: for (w, &word) in state.unit_uncovered_bits.iter().enumerate() {
                let mut bits = word;
                let base = w * 64;
                while bits != 0 {
                    let group = base + bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    if data.weights[group] > slack {
                        let view = &self.active_views[self.current_index];
                        forced = view.group_candidates(group).iter().copied().find(|&id| {
                            available_candidate(id as usize, &self.selected_flags, &self.excluded)
                        });
                        debug_assert!(forced.is_some());
                        break 'scan;
                    }
                }
            }
            let Some(id) = forced else {
                return true;
            };
            if self.selected_ids.len() >= self.exact_count || !self.charge() {
                return false;
            }
            self.add_solution(id as usize);
            let buf = next_buf.get_or_insert_with(|| {
                let mut b = self.covered_buffers.pop().unwrap_or_default();
                b.clear();
                b.extend_from_slice(initial_covered);
                b
            });
            or_into(buf, self.solution_coverage.row(id as usize));
        }
    }

    #[cfg(test)]
    fn assert_state(&self) {
        for (c, cands) in self.case_candidates.iter().enumerate() {
            let expected = cands
                .iter()
                .filter(|&&id| {
                    available_candidate(id as usize, &self.selected_flags, &self.excluded)
                })
                .count() as u32;
            assert_eq!(self.case_available_count[c], expected);
        }
        for (data, state) in self.threshold_data.iter().zip(&self.states) {
            let mut good = 0;
            let mut dead = 0;
            let mut gains = vec![0u32; self.selected_flags.len()];
            for group in 0..data.weights.len() {
                let ids = data.group_candidates(group);
                let cover = ids
                    .iter()
                    .filter(|&&id| self.selected_flags[id as usize])
                    .count();
                let available = ids
                    .iter()
                    .filter(|&&id| {
                        available_candidate(id as usize, &self.selected_flags, &self.excluded)
                    })
                    .count();
                assert_eq!(state.counts[group].cover as usize, cover);
                assert_eq!(state.counts[group].avail as usize, available);
                assert_eq!(bit_is_set(&state.uncovered_group_bits, group), cover == 0);
                assert_eq!(
                    bit_is_set(&state.unit_uncovered_bits, group),
                    cover == 0 && available == 1
                );
                if cover > 0 {
                    good += data.weights[group];
                } else {
                    if available == 0 {
                        dead += data.weights[group];
                    }
                    for &id in ids {
                        gains[id as usize] += data.weights[group];
                    }
                }
            }
            assert_eq!(state.good, good);
            assert_eq!(state.dead_bad, dead);
            for &id in &self.active_ids {
                assert_eq!(state.gains[id], gains[id]);
            }
        }
    }

    fn run(&mut self, covered: &[u64]) {
        if !self.charge() {
            return;
        }
        if CURRENT_PROPAGATION {
            let checkpoint = self.selected_ids.len();
            let mut next_buf: Option<Vec<u64>> = None;
            if self.propagate_current(covered, &mut next_buf) {
                match next_buf.as_deref() {
                    Some(buf) => self.run_body(buf),
                    None => self.run_body(covered),
                }
            }
            while self.selected_ids.len() > checkpoint {
                let id = *self.selected_ids.last().unwrap();
                self.remove_solution(id as usize);
            }
            if let Some(buf) = next_buf {
                self.covered_buffers.push(buf);
            }
        } else {
            self.run_body(covered);
        }
    }

    fn run_body(&mut self, covered: &[u64]) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.searched_states.is_multiple_of(1_000_000)
            && std::env::var_os("SFINDER_QUALITY_TRACE").is_some()
        {
            eprintln!(
                "quality-bnb states={} depth={} current={} best={}",
                self.searched_states,
                self.selected_ids.len(),
                self.states[self.current_index].good,
                self.best_current
            );
        }
        let depth = self.selected_ids.len();
        if depth > self.exact_count {
            return;
        }
        let slots = self.exact_count - depth;
        if !self.prior_possible(slots) {
            return;
        }
        let (ok, eq_best) = self.check_current_bound(slots);
        if !ok {
            return;
        }
        if self.stable_tie && eq_best {
            if !optimistic_lex_completion_into(
                &self.selected_ids,
                &self.active_ids,
                &self.selected_flags,
                &self.excluded,
                self.exact_count,
                &mut self.lex_scratch,
            ) {
                return;
            }
            if self.lex_scratch.as_slice() >= self.best_selected.as_slice() {
                return;
            }
        }

        if is_full(covered, self.full) {
            if depth != self.exact_count {
                return;
            }
            for index in 0..self.current_index {
                if self.states[index].good != self.prior_targets[index] {
                    return;
                }
            }
            let current = self.states[self.current_index].good;
            let mut stable = self.selected_ids.clone();
            stable.sort_unstable();
            if current > self.best_current
                || (self.stable_tie
                    && current == self.best_current
                    && stable.as_slice() < self.best_selected.as_slice())
            {
                self.best_current = current;
                self.best_selected = stable;
            }
            return;
        }
        if slots == 0 {
            return;
        }

        let mut uncovered = self.covered_buffers.pop().unwrap_or_default();
        uncovered.resize(self.full.len(), 0);
        let mut nz_words = self.nz_buffers.pop().unwrap_or_default();
        nz_words.clear();
        let remaining = compute_uncovered_nz(covered, self.full, &mut uncovered, &mut nz_words);
        let Some((case, available)) =
            choose_available_case_fast(&uncovered, &nz_words, &self.case_available_count)
        else {
            self.nz_buffers.push(nz_words);
            self.covered_buffers.push(uncovered);
            return;
        };
        if available == 0 {
            self.nz_buffers.push(nz_words);
            self.covered_buffers.push(uncovered);
            return;
        }
        if available_lower_bound_prunes(
            &uncovered,
            &nz_words,
            remaining,
            slots,
            &self.case_candidates[case],
            self.solution_coverage,
            self.candidates_by_size,
            &self.selected_flags,
            &self.excluded,
        ) {
            self.nz_buffers.push(nz_words);
            self.covered_buffers.push(uncovered);
            return;
        }

        let b_start = self.branches_scratch.len();
        let cur_gains = &self.states[self.current_index].gains;
        for &id in &self.case_candidates[case] {
            let idx = id as usize;
            if available_candidate(idx, &self.selected_flags, &self.excluded) {
                let qg = cur_gains[idx];
                let pg = gain_uncovered_nz(self.solution_coverage.row(idx), &uncovered, &nz_words);
                self.branches_scratch.push((id, qg, pg));
            }
        }
        self.branches_scratch[b_start..].sort_unstable_by(|a, b| {
            b.1.cmp(&a.1).then(b.2.cmp(&a.2)).then(a.0.cmp(&b.0))
        });

        let b_end = self.branches_scratch.len();
        let excl_start = self.excluded_scratch.len();
        for idx in b_start..b_end {
            if self.budget_exceeded {
                break;
            }
            let (id_u32, a_qg, a_pg) = self.branches_scratch[idx];
            let id = id_u32 as usize;
            if !available_candidate(id, &self.selected_flags, &self.excluded) {
                continue;
            }
            // Earlier branches [b_start..idx] are already excluded, and later
            // branches [idx+1..b_end] are sorted descending by (qg, pg, id asc).
            // So only equal-(qg, pg) later branches with b > a can dominate `a`,
            // which is impossible when `stable_tie` is true or `current_index == 0`.
            let dominated = if !self.stable_tie && self.current_index > 0 {
                dynamic_branch_dominated(
                    id,
                    a_qg,
                    a_pg,
                    &DynamicDominanceContext {
                        branches: &self.branches_scratch[idx + 1..b_end],
                        uncovered: &uncovered,
                        nz_words: &nz_words,
                        solution_coverage: self.solution_coverage,
                        threshold_data: self.threshold_data,
                        states: &self.states,
                        selected: &self.selected_flags,
                        excluded: &self.excluded,
                        stable_tie: self.stable_tie,
                    },
                )
            } else {
                false
            };
            #[cfg(test)]
            debug_assert_eq!(
                dominated,
                dynamic_branch_dominated(
                    id,
                    a_qg,
                    a_pg,
                    &DynamicDominanceContext {
                        branches: &self.branches_scratch[b_start..b_end],
                        uncovered: &uncovered,
                        nz_words: &nz_words,
                        solution_coverage: self.solution_coverage,
                        threshold_data: self.threshold_data,
                        states: &self.states,
                        selected: &self.selected_flags,
                        excluded: &self.excluded,
                        stable_tie: self.stable_tie,
                    },
                )
            );
            if dominated {
                self.exclude_solution(id);
                self.excluded_scratch.push(id);
                continue;
            }
            let mut next = self.covered_buffers.pop().unwrap_or_default();
            or_copy_into(&mut next, covered, self.solution_coverage.row(id));
            self.add_solution(id);
            self.run(&next);
            self.covered_buffers.push(next);
            self.remove_solution(id);
            if self.budget_exceeded {
                break;
            }
            self.exclude_solution(id);
            self.excluded_scratch.push(id);
        }
        self.nz_buffers.push(nz_words);
        self.covered_buffers.push(uncovered);
        for idx in (excl_start..self.excluded_scratch.len()).rev() {
            let id = self.excluded_scratch[idx];
            self.include_solution(id);
        }
        self.excluded_scratch.truncate(excl_start);
        self.branches_scratch.truncate(b_start);
    }
}

fn fixed_quality_internal(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    exact_count: usize,
    seed_selected: &[u32],
    locked_prefix: &[u32],
    state_budget: Option<u64>,
    proven_prefix: Option<&mut Vec<u32>>,
) -> Option<BoundedQualityResult> {
    fixed_quality_impl::<
        { cfg!(feature = "threshold-current-propagation") },
        { cfg!(feature = "threshold-root-forced") },
    >(
        raw_cases,
        solution_count,
        exact_count,
        seed_selected,
        locked_prefix,
        state_budget,
        proven_prefix,
    )
}

fn fixed_quality_impl<const CURRENT_PROPAGATION: bool, const ROOT_FORCED: bool>(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    exact_count: usize,
    seed_selected: &[u32],
    locked_prefix: &[u32],
    state_budget: Option<u64>,
    proven_prefix: Option<&mut Vec<u32>>,
) -> Option<BoundedQualityResult> {
    fixed_quality_with_preparation::<CURRENT_PROPAGATION, ROOT_FORCED, false>(
        raw_cases,
        solution_count,
        exact_count,
        seed_selected,
        locked_prefix,
        state_budget,
        proven_prefix,
    )
}

fn fixed_quality_with_preparation<
    const CURRENT_PROPAGATION: bool,
    const ROOT_FORCED: bool,
    const EAGER: bool,
>(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    exact_count: usize,
    seed_selected: &[u32],
    locked_prefix: &[u32],
    state_budget: Option<u64>,
    mut proven_prefix: Option<&mut Vec<u32>>,
) -> Option<BoundedQualityResult> {
    if let Some(prefix) = proven_prefix.as_deref_mut() {
        prefix.clear();
    }
    if raw_cases.is_empty() {
        let result = MinimumCoverResult {
            selected: Vec::new(),
            quality: Vec::new(),
            searched_states: 0,
        };
        return (exact_count == 0).then_some(BoundedQualityResult::Exact(result));
    }
    if solution_count == 0 || exact_count == 0 || seed_selected.len() != exact_count {
        return None;
    }
    let normalized = normalize_quality_cases(raw_cases, solution_count)?;
    let mut forced = Vec::new();
    if ROOT_FORCED {
        for row in &normalized {
            if row.len() == 1 {
                forced.push(row[0].0);
            }
        }
        forced.sort_unstable();
        forced.dedup();
        if forced.len() > exact_count {
            return None;
        }
    }
    let mut seed = seed_selected.to_vec();
    seed.sort_unstable();
    seed.dedup();
    if seed.len() != exact_count || seed.iter().any(|&id| id as usize >= solution_count) {
        return None;
    }

    let (primary_coverage, primary_popcount, best_case_for_sol) =
        full_primary_coverage(&normalized, solution_count);
    let mut seed_primary = vec![0u64; normalized.len().div_ceil(64)];
    for &id in &seed {
        or_into(&mut seed_primary, primary_coverage.row(id as usize));
    }
    let mut all_primary = vec![u64::MAX; seed_primary.len()];
    if let Some(last) = all_primary.last_mut() {
        let rem = normalized.len() & 63;
        if rem != 0 {
            *last = (1u64 << rem) - 1;
        }
    }
    if !is_full(&seed_primary, &all_primary) {
        return None;
    }

    let weighted_rows = compress_weighted_rows(&normalized);
    let mut levels: Vec<u32> = weighted_rows
        .iter()
        .flat_map(|(row, _)| row.iter().map(|&(_, quality)| quality))
        .collect();
    levels.sort_unstable();
    levels.dedup();
    if levels.len() > 1 {
        levels.remove(0);
    }
    let mut threshold_data: Vec<QualityThresholdData> = if EAGER {
        levels
            .iter()
            .map(|&threshold| {
                QualityThresholdData::build_weighted(&weighted_rows, solution_count, threshold)
            })
            .collect()
    } else {
        Vec::new()
    };

    if locked_prefix.len() > levels.len() {
        return None;
    }
    for (index, &target) in locked_prefix.iter().enumerate() {
        if threshold_count_for_selected_weighted(
            &weighted_rows,
            &seed,
            levels[index],
            solution_count,
        ) != target
        {
            return None;
        }
    }

    let need_levels = levels.len().saturating_sub(locked_prefix.len())
        + usize::from(!levels.is_empty() && locked_prefix.len() == levels.len());
    let mut primary_coverage = Some(primary_coverage);
    let mut best_case_for_sol = Some(best_case_for_sol);
    let primary_dominators = if state_budget != Some(0) && need_levels > 1 {
        let cached = try_compute_primary_dominators(
            &normalized,
            primary_coverage.as_ref().unwrap(),
            &primary_popcount,
            best_case_for_sol.as_ref().unwrap(),
        );
        if cached.is_some() {
            primary_coverage = None;
            best_case_for_sol = None;
        }
        cached
    } else {
        None
    };

    let mut best = seed;
    let mut targets = locked_prefix.to_vec();
    let mut searched_states = 0u64;
    let mut prev_active_candidate: Option<Vec<bool>> = None;
    let mut cached_kernel: Option<ThresholdPrimaryKernel> = None;
    let mut active_views: Vec<ActiveGroupView> = Vec::new();

    for current_index in locked_prefix.len()..levels.len() {
        let remaining_budget = state_budget.map(|limit| limit.saturating_sub(searched_states));
        if remaining_budget == Some(0) {
            return Some(BoundedQualityResult::BudgetExceeded(MinimumCoverResult {
                selected: best.clone(),
                quality: quality_vector(&normalized, &best, solution_count),
                searched_states,
            }));
        }
        while threshold_data.len() <= current_index {
            let threshold = levels[threshold_data.len()];
            threshold_data.push(QualityThresholdData::build_weighted(
                &weighted_rows,
                solution_count,
                threshold,
            ));
        }
        let stable_tie = current_index + 1 == levels.len();
        let active_candidate = threshold_static_active_candidates(
            &normalized,
            primary_coverage.as_ref(),
            &primary_popcount,
            best_case_for_sol.as_deref(),
            primary_dominators.as_ref(),
            &threshold_data,
            current_index,
            stable_tie,
        );
        if prev_active_candidate.as_deref() != Some(active_candidate.as_slice()) {
            cached_kernel = Some(kernelize_primary_for_candidates(
                &normalized,
                solution_count,
                &active_candidate,
            )?);
            active_views.clear();
            prev_active_candidate = Some(active_candidate.clone());
        }
        while active_views.len() <= current_index {
            let idx = active_views.len();
            active_views.push(ActiveGroupView::build(&threshold_data[idx], &active_candidate));
        }
        let kernel = cached_kernel.as_ref().unwrap();
        let mut case_candidates = kernel.base_case_candidates.clone();

        let incumbent = threshold_count_for_selected_weighted(
            &weighted_rows,
            &best,
            levels[current_index],
            solution_count,
        );
        let cur_td = &threshold_data[current_index];
        let current_size: Vec<u32> = (0..solution_count)
            .map(|sol| {
                cur_td
                    .candidate_groups(sol)
                    .iter()
                    .map(|&g| cur_td.weights[g as usize])
                    .sum()
            })
            .collect();
        let mut best_flag = vec![false; solution_count];
        for &id in &best {
            best_flag[id as usize] = true;
        }
        for candidates in &mut case_candidates {
            candidates.sort_unstable_by(|a, b| {
                best_flag[*b as usize]
                    .cmp(&best_flag[*a as usize])
                    .then(current_size[*b as usize].cmp(&current_size[*a as usize]))
                    .then(a.cmp(b))
            });
        }
        let states: Vec<QualityThresholdState> = threshold_data[..=current_index]
            .iter()
            .zip(&active_views[..=current_index])
            .map(|(data, view)| QualityThresholdState::new_for_active(data, view, solution_count))
            .collect();
        if forced.iter().any(|&id| !active_candidate[id as usize]) {
            return None;
        }
        let active_ids: Vec<usize> = (0..solution_count)
            .filter(|&id| active_candidate[id])
            .collect();
        let case_available_count: Vec<u32> = case_candidates.iter().map(|c| c.len() as u32).collect();
        let mut search = SequentialThresholdSearch::<CURRENT_PROPAGATION, ROOT_FORCED> {
            covered_buffers: Vec::new(),
            nz_buffers: Vec::new(),
            branches_scratch: Vec::new(),
            excluded_scratch: Vec::new(),
            pair_scratch: Vec::new(),
            lex_scratch: Vec::with_capacity(exact_count),
            full: &kernel.full,
            case_candidates: &case_candidates,
            solution_coverage: &kernel.solution_coverage,
            candidates_by_size: &kernel.candidates_by_size,
            sol_to_cases: &kernel.sol_to_cases,
            active_ids,
            case_available_count,
            threshold_data: &threshold_data[..=current_index],
            active_views: &active_views[..=current_index],
            prior_targets: &targets,
            current_index,
            exact_count,
            stable_tie,
            best_current: incumbent,
            best_selected: best.clone(),
            selected_flags: vec![false; solution_count],
            excluded: active_candidate.iter().map(|&active| !active).collect(),
            selected_ids: Vec::with_capacity(exact_count),
            states,
            searched_states: 0,
            state_budget: remaining_budget,
            budget_exceeded: false,
        };
        search.start(&forced);
        searched_states += search.searched_states;
        best = search.best_selected;
        if search.budget_exceeded {
            return Some(BoundedQualityResult::BudgetExceeded(MinimumCoverResult {
                selected: best.clone(),
                quality: quality_vector(&normalized, &best, solution_count),
                searched_states,
            }));
        }
        targets.push(search.best_current);
        if let Some(prefix) = proven_prefix.as_deref_mut() {
            prefix.clone_from(&targets);
        }
    }

    if !levels.is_empty() && locked_prefix.len() == levels.len() {
        let remaining_budget = state_budget.map(|limit| limit.saturating_sub(searched_states));
        if remaining_budget == Some(0) {
            return Some(BoundedQualityResult::BudgetExceeded(MinimumCoverResult {
                selected: best.clone(),
                quality: quality_vector(&normalized, &best, solution_count),
                searched_states,
            }));
        }
        while threshold_data.len() < levels.len() {
            let threshold = levels[threshold_data.len()];
            threshold_data.push(QualityThresholdData::build_weighted(
                &weighted_rows,
                solution_count,
                threshold,
            ));
        }
        let last = levels.len() - 1;
        let active_candidate = threshold_static_active_candidates(
            &normalized,
            primary_coverage.as_ref(),
            &primary_popcount,
            best_case_for_sol.as_deref(),
            primary_dominators.as_ref(),
            &threshold_data,
            last,
            true,
        );
        let kernel =
            kernelize_primary_for_candidates(&normalized, solution_count, &active_candidate)?;
        let mut case_candidates = kernel.base_case_candidates.clone();
        let mut best_flag = vec![false; solution_count];
        for &id in &best {
            best_flag[id as usize] = true;
        }
        for candidates in &mut case_candidates {
            candidates.sort_unstable_by(|a, b| {
                best_flag[*b as usize]
                    .cmp(&best_flag[*a as usize])
                    .then(a.cmp(b))
            });
        }
        let locked_views: Vec<ActiveGroupView> = threshold_data
            .iter()
            .map(|data| ActiveGroupView::build(data, &active_candidate))
            .collect();
        let states: Vec<QualityThresholdState> = threshold_data
            .iter()
            .zip(&locked_views)
            .map(|(data, view)| QualityThresholdState::new_for_active(data, view, solution_count))
            .collect();
        if forced.iter().any(|&id| !active_candidate[id as usize]) {
            return None;
        }
        let active_ids: Vec<usize> = (0..solution_count)
            .filter(|&id| active_candidate[id])
            .collect();
        let case_available_count: Vec<u32> = case_candidates.iter().map(|c| c.len() as u32).collect();
        let mut search = SequentialThresholdSearch::<CURRENT_PROPAGATION, ROOT_FORCED> {
            covered_buffers: Vec::new(),
            nz_buffers: Vec::new(),
            branches_scratch: Vec::new(),
            excluded_scratch: Vec::new(),
            pair_scratch: Vec::new(),
            lex_scratch: Vec::with_capacity(exact_count),
            full: &kernel.full,
            case_candidates: &case_candidates,
            solution_coverage: &kernel.solution_coverage,
            candidates_by_size: &kernel.candidates_by_size,
            sol_to_cases: &kernel.sol_to_cases,
            active_ids,
            case_available_count,
            threshold_data: &threshold_data,
            active_views: &locked_views,
            prior_targets: &locked_prefix[..last],
            current_index: last,
            exact_count,
            stable_tie: true,
            best_current: locked_prefix[last],
            best_selected: best.clone(),
            selected_flags: vec![false; solution_count],
            excluded: active_candidate.iter().map(|&active| !active).collect(),
            selected_ids: Vec::with_capacity(exact_count),
            states,
            searched_states: 0,
            state_budget: remaining_budget,
            budget_exceeded: false,
        };
        search.start(&forced);
        searched_states += search.searched_states;
        best = search.best_selected;
        if search.budget_exceeded {
            return Some(BoundedQualityResult::BudgetExceeded(MinimumCoverResult {
                selected: best.clone(),
                quality: quality_vector(&normalized, &best, solution_count),
                searched_states,
            }));
        }
        if search.best_current != locked_prefix[last] {
            return None;
        }
    }

    let quality = quality_vector(&normalized, &best, solution_count);
    Some(BoundedQualityResult::Exact(MinimumCoverResult {
        selected: best,
        quality,
        searched_states,
    }))
}

pub fn exact_quality_cover_at_count_bounded(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    exact_count: usize,
    seed_selected: &[u32],
    state_budget: Option<u64>,
) -> Option<BoundedQualityResult> {
    fixed_quality_internal(
        raw_cases,
        solution_count,
        exact_count,
        seed_selected,
        &[],
        state_budget,
        None,
    )
}

pub fn exact_quality_cover_at_count_progress_bounded(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    exact_count: usize,
    seed_selected: &[u32],
    state_budget: Option<u64>,
) -> Option<(BoundedQualityResult, Vec<u32>)> {
    let mut prefix = Vec::new();
    let result = fixed_quality_internal(
        raw_cases,
        solution_count,
        exact_count,
        seed_selected,
        &[],
        state_budget,
        Some(&mut prefix),
    )?;
    Some((result, prefix))
}

pub fn exact_quality_cover_at_count(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    exact_count: usize,
    seed_selected: &[u32],
) -> Option<MinimumCoverResult> {
    match fixed_quality_internal(
        raw_cases,
        solution_count,
        exact_count,
        seed_selected,
        &[],
        None,
        None,
    )? {
        BoundedQualityResult::Exact(result) => Some(result),
        BoundedQualityResult::BudgetExceeded(_) => unreachable!(),
    }
}

pub fn exact_quality_cover_at_count_with_locked_prefix(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    exact_count: usize,
    seed_selected: &[u32],
    locked_prefix: &[u32],
) -> Option<MinimumCoverResult> {
    match fixed_quality_internal(
        raw_cases,
        solution_count,
        exact_count,
        seed_selected,
        locked_prefix,
        None,
        None,
    )? {
        BoundedQualityResult::Exact(result) => Some(result),
        BoundedQualityResult::BudgetExceeded(_) => unreachable!(),
    }
}

#[cfg(test)]
#[path = "min_cover_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "threshold_candidate_tests.rs"]
mod threshold_candidate_tests;
