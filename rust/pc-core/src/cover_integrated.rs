use crate::{FastMap, FastSet};

use super::bitmatrix::{
    FlatBitMatrix, StaticCoverModel, compute_uncovered_nz, first_uncovered_case_nz,
    gain_uncovered_nz, greedy_cover, is_full, lower_bound_prunes, minimal_active_id_rows,
    normalize_quality_cases, or_copy_into, quality_candidate_dominance_mask,
};
use super::size::{DEFAULT_MAX_SIZE_MEMO_BYTES, SizeSearch};
use super::{BoundedCoverResult, CoverResult};

pub(super) fn quality_vector(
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

pub(super) const QUALITY_HISTOGRAM_SWITCH_COMPLETE_COVERS: u64 = 64;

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
pub(super) struct QualityHistogramState {
    pub(super) quality_values: Vec<u32>,
    class_mult: Vec<usize>,
    sol_class_offsets: Vec<u32>,
    sol_class_entries: Vec<(u32, u32)>,
    class_stack_offsets: Vec<u32>,
    pub(super) active_stack: Vec<u32>,
    active_len: Vec<u16>,
    pub(super) histogram: Vec<usize>,
}

impl QualityHistogramState {
    #[cfg(test)]
    pub(super) fn build(
        raw_cases: &[Vec<(u32, u32)>],
        solution_count: usize,
        selected: &[u32],
    ) -> Self {
        Self::build_with_depth(raw_cases, solution_count, selected, solution_count)
    }

    pub(super) fn build_with_depth(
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
        assert!(
            depth_cap <= usize::from(u16::MAX),
            "QualityHistogramState active_len requires depth <= u16::MAX"
        );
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

    pub(super) fn push(&mut self, solution: u32) {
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

    pub(super) fn pop(&mut self, solution: u32) {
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
    pub(super) fn quality_vector(&self) -> Vec<u32> {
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
        if let (Some(state), Some(hist)) = (
            self.quality_histogram.as_ref(),
            self.best_histogram.as_ref(),
        ) {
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
        let remaining = compute_uncovered_nz(
            covered,
            &self.model.full,
            &mut uncovered,
            &mut self.nz_scratch,
        );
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
            or_copy_into(
                &mut next,
                covered,
                self.model.solution_coverage.row(solution as usize),
            );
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
            }
            if self.budget_exceeded {
                break;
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

pub(super) fn solve_cover_optimal_with_histogram_switch(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    histogram_switch_after: u64,
) -> Option<CoverResult> {
    solve_cover_optimal_with_limits(
        raw_cases,
        solution_count,
        histogram_switch_after,
        DEFAULT_MAX_SIZE_MEMO_BYTES,
    )
}

pub(super) fn solve_cover_optimal_with_limits(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    histogram_switch_after: u64,
    max_memo_bytes: usize,
) -> Option<CoverResult> {
    if raw_cases.is_empty() {
        return Some(CoverResult {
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
    let mut size = SizeSearch::new(&model, greedy_stable, None, max_memo_bytes);
    size.run(&vec![0u64; words], &mut Vec::new());
    let (best_count, size_states) = (size.best_count, size.searched_states);
    drop(size);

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
        best_count,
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
        if greedy.len() == best_count {
            let mut fallback = greedy;
            fallback.sort_unstable();
            Some(fallback)
        } else {
            None
        }
    })?;
    let quality = best_search.finish_quality(&selected);

    Some(CoverResult {
        selected,
        quality,
        searched_states: size_states + best_search.searched_states,
    })
}

pub fn solve_cover_optimal(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
) -> Option<CoverResult> {
    solve_cover_optimal_with_histogram_switch(
        raw_cases,
        solution_count,
        QUALITY_HISTOGRAM_SWITCH_COMPLETE_COVERS,
    )
}

pub(super) fn solve_quality_integrated_bounded_with_histogram_switch(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    cover_size: usize,
    seed_selected: &[u32],
    state_budget: Option<u64>,
    histogram_switch_after: u64,
    candidate_dominance: bool,
) -> Option<BoundedCoverResult> {
    solve_quality_integrated_with_options(
        raw_cases,
        solution_count,
        cover_size,
        seed_selected,
        state_budget,
        histogram_switch_after,
        candidate_dominance,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn solve_quality_integrated_with_options(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    cover_size: usize,
    seed_selected: &[u32],
    state_budget: Option<u64>,
    histogram_switch_after: u64,
    candidate_dominance: bool,
    partition_siblings: bool,
) -> Option<BoundedCoverResult> {
    if partition_siblings {
        integrated_with_options_impl::<true>(
            raw_cases,
            solution_count,
            cover_size,
            seed_selected,
            state_budget,
            histogram_switch_after,
            candidate_dominance,
        )
    } else {
        integrated_with_options_impl::<false>(
            raw_cases,
            solution_count,
            cover_size,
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
    cover_size: usize,
    seed_selected: &[u32],
    state_budget: Option<u64>,
    histogram_switch_after: u64,
    candidate_dominance: bool,
) -> Option<BoundedCoverResult> {
    if raw_cases.is_empty() {
        let result = CoverResult {
            selected: Vec::new(),
            quality: Vec::new(),
            searched_states: 0,
        };
        return (cover_size == 0).then_some(BoundedCoverResult::Proven(result));
    }
    if solution_count == 0 || cover_size == 0 || seed_selected.len() != cover_size {
        return None;
    }

    let normalized = normalize_quality_cases(raw_cases, solution_count)?;
    let mut seed = seed_selected.to_vec();
    seed.sort_unstable();
    seed.dedup();
    if seed.len() != cover_size || seed.iter().any(|&id| id as usize >= solution_count) {
        return None;
    }

    let mut case_candidates = minimal_active_id_rows(&normalized, solution_count);
    // Validate seed on the full base coverage before zeroing dominated candidates.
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
        let dominated =
            quality_candidate_dominance_mask(&normalized, solution_count, &pre_coverage);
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
        best_count: cover_size,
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
    let result = CoverResult {
        selected,
        quality,
        searched_states: search.searched_states,
    };
    Some(if search.budget_exceeded {
        BoundedCoverResult::BudgetExceeded(result)
    } else {
        BoundedCoverResult::Proven(result)
    })
}

pub fn solve_quality_integrated_bounded(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    cover_size: usize,
    seed_selected: &[u32],
    state_budget: Option<u64>,
) -> Option<BoundedCoverResult> {
    solve_quality_integrated_bounded_with_histogram_switch(
        raw_cases,
        solution_count,
        cover_size,
        seed_selected,
        state_budget,
        QUALITY_HISTOGRAM_SWITCH_COMPLETE_COVERS,
        false,
    )
}

pub fn solve_quality_integrated_partitioned_bounded(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    cover_size: usize,
    seed_selected: &[u32],
    state_budget: Option<u64>,
) -> Option<BoundedCoverResult> {
    solve_quality_integrated_with_options(
        raw_cases,
        solution_count,
        cover_size,
        seed_selected,
        state_budget,
        QUALITY_HISTOGRAM_SWITCH_COMPLETE_COVERS,
        false,
        true,
    )
}

pub fn solve_quality_integrated_dominance_bounded(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    cover_size: usize,
    seed_selected: &[u32],
    state_budget: Option<u64>,
) -> Option<BoundedCoverResult> {
    solve_quality_integrated_bounded_with_histogram_switch(
        raw_cases,
        solution_count,
        cover_size,
        seed_selected,
        state_budget,
        QUALITY_HISTOGRAM_SWITCH_COMPLETE_COVERS,
        true,
    )
}

#[cfg(test)]
pub(super) fn solve_quality_integrated(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    cover_size: usize,
    seed_selected: &[u32],
) -> Option<CoverResult> {
    match solve_quality_integrated_bounded(
        raw_cases,
        solution_count,
        cover_size,
        seed_selected,
        None,
    )? {
        BoundedCoverResult::Proven(result) => Some(result),
        BoundedCoverResult::BudgetExceeded(_) => unreachable!(),
    }
}
