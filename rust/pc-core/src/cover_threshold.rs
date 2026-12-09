#[cfg(test)]
use super::bitmatrix::bit_is_set;
use super::bitmatrix::{
    FlatBitMatrix, available_candidate, available_lower_bound_prunes, compute_uncovered_nz,
    gain_uncovered_nz, is_full, normalize_quality_cases, or_copy_into, or_into,
};
use super::integrated::quality_vector;
use super::threshold_model::{
    ActiveGroupView, DynamicDominanceContext, QualityThresholdData, QualityThresholdState,
    ThresholdCoverKernel, choose_available_case_fast, compress_weighted_rows,
    dynamic_branch_dominated, exact_pair_gain_bound, full_base_coverage,
    kernelize_base_cover_for_candidates, optimistic_lex_completion_into,
    threshold_count_for_selected_weighted, threshold_static_active_candidates,
    top_available_gain_sum_and_max, try_compute_cover_dominators,
};
use super::{BoundedCoverResult, CoverResult};

struct SequentialThresholdSearch<'a> {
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
    // Depth at which the selected prefix satisfied a proven target. Its state
    // stays unchanged until that selection is undone.
    prior_frozen_len: Vec<usize>,
    freeze_prior_from: usize,
    current_index: usize,
    cover_size: usize,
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

impl SequentialThresholdSearch<'_> {
    fn add_solution(&mut self, solution: usize) {
        self.selected_flags[solution] = true;
        self.selected_ids.push(solution as u32);
        for &c in &self.sol_to_cases[solution] {
            self.case_available_count[c as usize] -= 1;
        }
        for (i, frozen) in self.prior_frozen_len.iter_mut().enumerate() {
            if *frozen != usize::MAX {
                continue;
            }
            self.states[i].add_active::<false>(
                &self.threshold_data[i],
                &self.active_views[i],
                solution,
            );
            if i >= self.freeze_prior_from && self.states[i].good >= self.prior_targets[i] {
                *frozen = self.selected_ids.len();
            }
        }
        let i = self.current_index;
        self.states[i].add_active::<true>(&self.threshold_data[i], &self.active_views[i], solution);
        #[cfg(test)]
        self.assert_state();
    }

    fn remove_solution(&mut self, solution: usize) {
        let i = self.current_index;
        self.states[i].remove_active::<true>(
            &self.threshold_data[i],
            &self.active_views[i],
            solution,
        );
        for (i, frozen) in self.prior_frozen_len.iter_mut().enumerate() {
            if *frozen < self.selected_ids.len() {
                continue;
            }
            *frozen = usize::MAX;
            self.states[i].remove_active::<false>(
                &self.threshold_data[i],
                &self.active_views[i],
                solution,
            );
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
        for (i, &frozen) in self.prior_frozen_len.iter().enumerate() {
            if frozen == usize::MAX {
                self.states[i].disable_candidate::<false>(&self.threshold_data[i], solution);
            }
        }
        let i = self.current_index;
        self.states[i].disable_candidate::<true>(&self.threshold_data[i], solution);
        #[cfg(test)]
        self.assert_state();
    }

    fn include_solution(&mut self, solution: usize) {
        debug_assert!(self.excluded[solution]);
        for (i, &frozen) in self.prior_frozen_len.iter().enumerate() {
            if frozen == usize::MAX {
                self.states[i].enable_candidate::<false>(&self.threshold_data[i], solution);
            }
        }
        let i = self.current_index;
        self.states[i].enable_candidate::<true>(&self.threshold_data[i], solution);
        for &c in &self.sol_to_cases[solution] {
            self.case_available_count[c as usize] += 1;
        }
        self.excluded[solution] = false;
        #[cfg(test)]
        self.assert_state();
    }

    fn prior_possible(&mut self, slots: usize) -> bool {
        for index in 0..self.current_index {
            if self.prior_frozen_len[index] != usize::MAX {
                continue;
            }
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
                    let pair_sum = ((slots / 2) as u32)
                        .saturating_mul(pair)
                        .saturating_add(odd_bonus);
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
            let pair_gain = ((slots / 2) as u32)
                .saturating_mul(pair)
                .saturating_add(odd_bonus)
                .min(reachable_bad);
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
            if self.selected_ids.len() >= self.cover_size || !self.charge() {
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
        for (i, (data, state)) in self.threshold_data.iter().zip(&self.states).enumerate() {
            let track_unit = i == self.current_index;
            if !track_unit {
                assert!(state.unit_uncovered_bits.is_empty());
            }
            if i < self.current_index && self.prior_frozen_len[i] != usize::MAX {
                assert!(self.prior_frozen_len[i] <= self.selected_ids.len());
                assert!(self.selected_weight(i) >= self.prior_targets[i]);
                continue;
            }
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
                if track_unit {
                    assert_eq!(
                        bit_is_set(&state.unit_uncovered_bits, group),
                        cover == 0 && available == 1
                    );
                }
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

    #[cfg(test)]
    fn selected_weight(&self, level: usize) -> u32 {
        let data = &self.threshold_data[level];
        data.weights
            .iter()
            .enumerate()
            .filter_map(|(group, &weight)| {
                data.group_candidates(group)
                    .iter()
                    .any(|&id| self.selected_flags[id as usize])
                    .then_some(weight)
            })
            .sum()
    }

    fn run(&mut self, covered: &[u64]) {
        if !self.charge() {
            return;
        }
        let checkpoint = self.selected_ids.len();
        let mut next_buf: Option<Vec<u64>> = None;
        if self.propagate_current(covered, &mut next_buf) {
            self.run_body(next_buf.as_deref().unwrap_or(covered));
        }
        while self.selected_ids.len() > checkpoint {
            let id = *self.selected_ids.last().unwrap();
            self.remove_solution(id as usize);
        }
        if let Some(buf) = next_buf {
            self.covered_buffers.push(buf);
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
        if depth > self.cover_size {
            return;
        }
        let slots = self.cover_size - depth;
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
                self.cover_size,
                &mut self.lex_scratch,
            ) {
                return;
            }
            if self.lex_scratch.as_slice() >= self.best_selected.as_slice() {
                return;
            }
        }

        if is_full(covered, self.full) {
            if depth != self.cover_size {
                return;
            }
            for index in 0..self.current_index {
                if self.prior_frozen_len[index] != usize::MAX {
                    #[cfg(test)]
                    assert_eq!(self.selected_weight(index), self.prior_targets[index]);
                    continue;
                }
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
                        prior_frozen_len: &self.prior_frozen_len,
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
                        prior_frozen_len: &self.prior_frozen_len,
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

#[allow(clippy::too_many_arguments)]
pub(super) fn fixed_quality_internal(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    cover_size: usize,
    seed_selected: &[u32],
    locked_prefix: &[u32],
    state_budget: Option<u64>,
    mut proven_prefix: Option<&mut Vec<u32>>,
    any_tie: bool,
) -> Option<BoundedCoverResult> {
    if let Some(prefix) = proven_prefix.as_deref_mut() {
        prefix.clear();
    }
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
    let mut forced = Vec::new();
    for row in &normalized {
        if row.len() == 1 {
            forced.push(row[0].0);
        }
    }
    forced.sort_unstable();
    forced.dedup();
    if forced.len() > cover_size {
        return None;
    }
    let mut seed = seed_selected.to_vec();
    seed.sort_unstable();
    seed.dedup();
    if seed.len() != cover_size || seed.iter().any(|&id| id as usize >= solution_count) {
        return None;
    }

    let (base_coverage, base_popcount, best_case_for_sol) =
        full_base_coverage(&normalized, solution_count);
    let mut seed_base = vec![0u64; normalized.len().div_ceil(64)];
    for &id in &seed {
        or_into(&mut seed_base, base_coverage.row(id as usize));
    }
    let mut all_base = vec![u64::MAX; seed_base.len()];
    if let Some(last) = all_base.last_mut() {
        let rem = normalized.len() & 63;
        if rem != 0 {
            *last = (1u64 << rem) - 1;
        }
    }
    if !is_full(&seed_base, &all_base) {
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
    let mut threshold_data = Vec::new();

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
    let mut base_coverage = Some(base_coverage);
    let mut best_case_for_sol = Some(best_case_for_sol);
    let cover_dominators = if state_budget != Some(0) && need_levels > 1 {
        let cached = try_compute_cover_dominators(
            &normalized,
            base_coverage.as_ref().unwrap(),
            &base_popcount,
            best_case_for_sol.as_ref().unwrap(),
        );
        if cached.is_some() {
            base_coverage = None;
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
    let mut cached_kernel: Option<ThresholdCoverKernel> = None;
    let mut active_views: Vec<ActiveGroupView> = Vec::new();

    for current_index in locked_prefix.len()..levels.len() {
        let remaining_budget = state_budget.map(|limit| limit.saturating_sub(searched_states));
        if remaining_budget == Some(0) {
            return Some(budget_exceeded_result(
                &normalized,
                &best,
                solution_count,
                searched_states,
            ));
        }
        while threshold_data.len() <= current_index {
            let threshold = levels[threshold_data.len()];
            threshold_data.push(QualityThresholdData::build_weighted(
                &weighted_rows,
                solution_count,
                threshold,
            ));
        }
        let stable_tie = !any_tie && current_index + 1 == levels.len();
        let incumbent = threshold_count_for_selected_weighted(
            &weighted_rows,
            &best,
            levels[current_index],
            solution_count,
        );
        let cur_td = &threshold_data[current_index];
        if !stable_tie && incumbent == cur_td.total_weight {
            targets.push(incumbent);
            if let Some(prefix) = proven_prefix.as_deref_mut() {
                prefix.clone_from(&targets);
            }
            continue;
        }
        let active_candidate = threshold_static_active_candidates(
            &normalized,
            base_coverage.as_ref(),
            &base_popcount,
            best_case_for_sol.as_deref(),
            cover_dominators.as_ref(),
            &threshold_data,
            current_index,
            stable_tie,
        );
        if prev_active_candidate.as_deref() != Some(active_candidate.as_slice()) {
            cached_kernel = Some(kernelize_base_cover_for_candidates(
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
        let level = run_threshold_level(
            ThresholdLevel {
                kernel: cached_kernel.as_ref().unwrap(),
                active_candidate: &active_candidate,
                threshold_data: &threshold_data[..=current_index],
                active_views: &active_views[..=current_index],
                prior_targets: &targets,
                stable_tie,
                best_current: incumbent,
                size_tiebreak: true,
            },
            &best,
            &forced,
            locked_prefix.len(),
            cover_size,
            solution_count,
            remaining_budget,
        )?;
        searched_states += level.searched_states;
        best = level.best_selected;
        if level.budget_exceeded {
            return Some(budget_exceeded_result(
                &normalized,
                &best,
                solution_count,
                searched_states,
            ));
        }
        targets.push(level.best_current);
        if let Some(prefix) = proven_prefix.as_deref_mut() {
            prefix.clone_from(&targets);
        }
    }

    if !any_tie && !levels.is_empty() && locked_prefix.len() == levels.len() {
        let remaining_budget = state_budget.map(|limit| limit.saturating_sub(searched_states));
        if remaining_budget == Some(0) {
            return Some(budget_exceeded_result(
                &normalized,
                &best,
                solution_count,
                searched_states,
            ));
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
            base_coverage.as_ref(),
            &base_popcount,
            best_case_for_sol.as_deref(),
            cover_dominators.as_ref(),
            &threshold_data,
            last,
            true,
        );
        let kernel =
            kernelize_base_cover_for_candidates(&normalized, solution_count, &active_candidate)?;
        let locked_views: Vec<ActiveGroupView> = threshold_data
            .iter()
            .map(|data| ActiveGroupView::build(data, &active_candidate))
            .collect();
        let level = run_threshold_level(
            ThresholdLevel {
                kernel: &kernel,
                active_candidate: &active_candidate,
                threshold_data: &threshold_data,
                active_views: &locked_views,
                prior_targets: &locked_prefix[..last],
                stable_tie: true,
                best_current: locked_prefix[last],
                size_tiebreak: false,
            },
            &best,
            &forced,
            locked_prefix.len(),
            cover_size,
            solution_count,
            remaining_budget,
        )?;
        searched_states += level.searched_states;
        best = level.best_selected;
        if level.budget_exceeded {
            return Some(budget_exceeded_result(
                &normalized,
                &best,
                solution_count,
                searched_states,
            ));
        }
        if level.best_current != locked_prefix[last] {
            return None;
        }
    }

    let quality = quality_vector(&normalized, &best, solution_count);
    Some(BoundedCoverResult::Proven(CoverResult {
        selected: best,
        quality,
        searched_states,
    }))
}

fn budget_exceeded_result(
    normalized: &[Vec<(u32, u32)>],
    best: &[u32],
    solution_count: usize,
    searched_states: u64,
) -> BoundedCoverResult {
    BoundedCoverResult::BudgetExceeded(CoverResult {
        selected: best.to_vec(),
        quality: quality_vector(normalized, best, solution_count),
        searched_states,
    })
}

struct ThresholdLevel<'a> {
    kernel: &'a ThresholdCoverKernel,
    active_candidate: &'a [bool],
    // Levels 0..=current; the last entry is the level being searched.
    threshold_data: &'a [QualityThresholdData],
    active_views: &'a [ActiveGroupView],
    prior_targets: &'a [u32],
    stable_tie: bool,
    best_current: u32,
    // Order case candidates by current-level weight between incumbent
    // membership and id.
    size_tiebreak: bool,
}

struct ThresholdLevelOutcome {
    searched_states: u64,
    best_selected: Vec<u32>,
    best_current: u32,
    budget_exceeded: bool,
}

fn run_threshold_level(
    level: ThresholdLevel<'_>,
    best: &[u32],
    forced: &[u32],
    freeze_prior_from: usize,
    cover_size: usize,
    solution_count: usize,
    state_budget: Option<u64>,
) -> Option<ThresholdLevelOutcome> {
    let current_index = level.threshold_data.len() - 1;
    let kernel = level.kernel;
    let mut case_candidates = kernel.base_case_candidates.clone();
    let current_size: Option<Vec<u32>> = level.size_tiebreak.then(|| {
        let cur_td = &level.threshold_data[current_index];
        (0..solution_count)
            .map(|sol| {
                cur_td
                    .candidate_groups(sol)
                    .iter()
                    .map(|&g| cur_td.weights[g as usize])
                    .sum::<u32>()
            })
            .collect()
    });
    let mut best_flag = vec![false; solution_count];
    for &id in best {
        best_flag[id as usize] = true;
    }
    match &current_size {
        Some(current_size) => {
            for candidates in &mut case_candidates {
                candidates.sort_unstable_by(|a, b| {
                    best_flag[*b as usize]
                        .cmp(&best_flag[*a as usize])
                        .then(current_size[*b as usize].cmp(&current_size[*a as usize]))
                        .then(a.cmp(b))
                });
            }
        }
        None => {
            for candidates in &mut case_candidates {
                candidates.sort_unstable_by(|a, b| {
                    best_flag[*b as usize]
                        .cmp(&best_flag[*a as usize])
                        .then(a.cmp(b))
                });
            }
        }
    }
    let states = level_states(level.threshold_data, level.active_views, solution_count);
    if forced
        .iter()
        .any(|&id| !level.active_candidate[id as usize])
    {
        return None;
    }
    let active_ids: Vec<usize> = (0..solution_count)
        .filter(|&id| level.active_candidate[id])
        .collect();
    let case_available_count: Vec<u32> = case_candidates.iter().map(|c| c.len() as u32).collect();
    let mut search = SequentialThresholdSearch {
        covered_buffers: Vec::new(),
        nz_buffers: Vec::new(),
        branches_scratch: Vec::new(),
        excluded_scratch: Vec::new(),
        pair_scratch: Vec::new(),
        lex_scratch: Vec::with_capacity(cover_size),
        full: &kernel.full,
        case_candidates: &case_candidates,
        solution_coverage: &kernel.solution_coverage,
        candidates_by_size: &kernel.candidates_by_size,
        sol_to_cases: &kernel.sol_to_cases,
        active_ids,
        case_available_count,
        threshold_data: level.threshold_data,
        active_views: level.active_views,
        prior_targets: level.prior_targets,
        prior_frozen_len: level
            .prior_targets
            .iter()
            .enumerate()
            .map(|(i, &target)| {
                if i >= freeze_prior_from && target == 0 {
                    0
                } else {
                    usize::MAX
                }
            })
            .collect(),
        freeze_prior_from,
        current_index,
        cover_size,
        stable_tie: level.stable_tie,
        best_current: level.best_current,
        best_selected: best.to_vec(),
        selected_flags: vec![false; solution_count],
        excluded: level
            .active_candidate
            .iter()
            .map(|&active| !active)
            .collect(),
        selected_ids: Vec::with_capacity(cover_size),
        states,
        searched_states: 0,
        state_budget,
        budget_exceeded: false,
    };
    search.start(forced);
    Some(ThresholdLevelOutcome {
        searched_states: search.searched_states,
        best_selected: search.best_selected,
        best_current: search.best_current,
        budget_exceeded: search.budget_exceeded,
    })
}

fn level_states(
    levels: &[QualityThresholdData],
    views: &[ActiveGroupView],
    solution_count: usize,
) -> Vec<QualityThresholdState> {
    levels
        .iter()
        .zip(views)
        .enumerate()
        .map(|(i, (data, view))| {
            if i + 1 == levels.len() {
                QualityThresholdState::new_for_active_with_unit::<true>(data, view, solution_count)
            } else {
                QualityThresholdState::new_for_active_with_unit::<false>(data, view, solution_count)
            }
        })
        .collect()
}

pub fn solve_quality_threshold_bounded(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    cover_size: usize,
    seed_selected: &[u32],
    state_budget: Option<u64>,
) -> Option<BoundedCoverResult> {
    solve_quality_threshold_bounded_with_options(
        raw_cases,
        solution_count,
        cover_size,
        seed_selected,
        state_budget,
        false,
    )
}

pub fn solve_quality_threshold_bounded_with_options(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    cover_size: usize,
    seed_selected: &[u32],
    state_budget: Option<u64>,
    any_tie: bool,
) -> Option<BoundedCoverResult> {
    fixed_quality_internal(
        raw_cases,
        solution_count,
        cover_size,
        seed_selected,
        &[],
        state_budget,
        None,
        any_tie,
    )
}

pub fn solve_quality_threshold_progress_bounded(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    cover_size: usize,
    seed_selected: &[u32],
    state_budget: Option<u64>,
) -> Option<(BoundedCoverResult, Vec<u32>)> {
    let mut prefix = Vec::new();
    let result = fixed_quality_internal(
        raw_cases,
        solution_count,
        cover_size,
        seed_selected,
        &[],
        state_budget,
        Some(&mut prefix),
        false,
    )?;
    Some((result, prefix))
}

pub fn solve_quality_threshold(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    cover_size: usize,
    seed_selected: &[u32],
) -> Option<CoverResult> {
    match fixed_quality_internal(
        raw_cases,
        solution_count,
        cover_size,
        seed_selected,
        &[],
        None,
        None,
        false,
    )? {
        BoundedCoverResult::Proven(result) => Some(result),
        BoundedCoverResult::BudgetExceeded(_) => unreachable!(),
    }
}

/// `locked_prefix` must contain threshold counts already proven optimal for this matrix and K.
/// The seed must attain those counts; matching the seed alone does not prove optimality.
pub fn solve_quality_threshold_with_locked_prefix(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    cover_size: usize,
    seed_selected: &[u32],
    locked_prefix: &[u32],
) -> Option<CoverResult> {
    match fixed_quality_internal(
        raw_cases,
        solution_count,
        cover_size,
        seed_selected,
        locked_prefix,
        None,
        None,
        false,
    )? {
        BoundedCoverResult::Proven(result) => Some(result),
        BoundedCoverResult::BudgetExceeded(_) => unreachable!(),
    }
}

