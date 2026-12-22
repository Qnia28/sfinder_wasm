use crate::FastMap;

use super::bitmatrix::{
    FlatBitMatrix, available_candidate, clear_bit, minimal_row_indices_u32, set_bit, words_subset,
};

#[derive(Clone, Debug)]
pub(super) struct QualityThresholdData {
    pub(super) weights: Vec<u32>,
    pub(super) max_group_weight: u32,
    pub(super) group_cand_offsets: Vec<u32>,
    pub(super) group_cand_ids: Vec<u32>,
    pub(super) cand_group_offsets: Vec<u32>,
    pub(super) cand_group_ids: Vec<u32>,
    pub(super) candidate_group_bits: FlatBitMatrix,
    pub(super) total_weight: u32,
}

impl QualityThresholdData {
    #[inline]
    pub(super) fn group_candidates(&self, group: usize) -> &[u32] {
        let s = self.group_cand_offsets[group] as usize;
        let e = self.group_cand_offsets[group + 1] as usize;
        &self.group_cand_ids[s..e]
    }

    #[inline]
    pub(super) fn candidate_groups(&self, solution: usize) -> &[u32] {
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
    pub(super) fn build(cases: &[Vec<(u32, u32)>], solution_count: usize, threshold: u32) -> Self {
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

    pub(super) fn build_weighted(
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

pub(super) fn compress_weighted_rows(
    normalized: &[Vec<(u32, u32)>],
) -> Vec<(Vec<(u32, u32)>, u32)> {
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
    pub(super) static THRESHOLD_DATA_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Debug)]
pub(super) struct ActiveGroupView {
    offsets: Vec<u32>,
    ids: Vec<u32>,
}

impl ActiveGroupView {
    pub(super) fn build(data: &QualityThresholdData, active_candidate: &[bool]) -> Self {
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
    pub(super) fn group_candidates(&self, group: usize) -> &[u32] {
        let s = self.offsets[group] as usize;
        let e = self.offsets[group + 1] as usize;
        &self.ids[s..e]
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct GroupCount {
    pub(super) cover: u32,
    pub(super) avail: u32,
}

#[derive(Clone, Debug)]
pub(super) struct QualityThresholdState {
    pub(super) counts: Vec<GroupCount>,
    pub(super) gains: Vec<u32>,
    pub(super) uncovered_group_bits: Vec<u64>,
    pub(super) unit_uncovered_bits: Vec<u64>,
    pub(super) good: u32,
    pub(super) dead_bad: u32,
}

impl QualityThresholdState {
    #[cfg(test)]
    pub(super) fn new(data: &QualityThresholdData, solution_count: usize) -> Self {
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

    pub(super) fn new_for_active_with_unit<const TRACK_UNIT: bool>(
        data: &QualityThresholdData,
        view: &ActiveGroupView,
        solution_count: usize,
    ) -> Self {
        let group_count = data.weights.len();
        let group_words = group_count.div_ceil(64);
        let mut gains = vec![0u32; solution_count];
        let mut counts = Vec::with_capacity(group_count);
        let mut uncovered_group_bits = vec![0u64; group_words];
        let mut unit_uncovered_bits = if TRACK_UNIT {
            vec![0u64; group_words]
        } else {
            Vec::new()
        };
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
            } else if TRACK_UNIT && candidates.len() == 1 {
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

    pub(super) fn disable_candidate<const TRACK_UNIT: bool>(
        &mut self,
        data: &QualityThresholdData,
        solution: usize,
    ) {
        for &group in data.candidate_groups(solution) {
            let group = group as usize;
            let gc = &mut self.counts[group];
            let avail = gc.avail;
            debug_assert!(avail > 0);
            if gc.cover == 0 {
                if avail == 1 {
                    self.dead_bad += data.weights[group];
                    if TRACK_UNIT {
                        clear_bit(&mut self.unit_uncovered_bits, group);
                    }
                } else if TRACK_UNIT && avail == 2 {
                    set_bit(&mut self.unit_uncovered_bits, group);
                }
            }
            gc.avail = avail - 1;
        }
    }

    pub(super) fn enable_candidate<const TRACK_UNIT: bool>(
        &mut self,
        data: &QualityThresholdData,
        solution: usize,
    ) {
        for &group in data.candidate_groups(solution) {
            let group = group as usize;
            let gc = &mut self.counts[group];
            let avail = gc.avail;
            if gc.cover == 0 {
                if avail == 0 {
                    self.dead_bad -= data.weights[group];
                    if TRACK_UNIT {
                        set_bit(&mut self.unit_uncovered_bits, group);
                    }
                } else if TRACK_UNIT && avail == 1 {
                    clear_bit(&mut self.unit_uncovered_bits, group);
                }
            }
            gc.avail = avail + 1;
        }
    }

    #[cfg(test)]
    pub(super) fn add(&mut self, data: &QualityThresholdData, solution: usize) {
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
    pub(super) fn remove(&mut self, data: &QualityThresholdData, solution: usize) {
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
    pub(super) fn add_active<const TRACK_UNIT: bool>(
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
                if TRACK_UNIT {
                    clear_bit(&mut self.unit_uncovered_bits, group);
                }
                self.good += weight;
                for &candidate in view.group_candidates(group) {
                    self.gains[candidate as usize] -= weight;
                }
            }
            gc.cover += 1;
        }
    }

    pub(super) fn remove_active<const TRACK_UNIT: bool>(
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
                if TRACK_UNIT && new_avail == 1 {
                    set_bit(&mut self.unit_uncovered_bits, group);
                }
            }
        }
    }
}

pub(super) fn full_base_coverage(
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

// Bound precomputed cover-dominator pairs (~512 KiB max) so single-row or
// dense-equivalence matrices never allocate O(S^2) pair lists and instead fall
// back to the on-demand first-dominator scan.
pub(super) const COVER_DOMINATOR_PAIR_BUDGET: usize = 131_072;

pub(super) struct CoverDominators {
    offsets: Vec<u32>,
    // Packed as `(b as u32) | ((base_strict as u32) << 31)`.
    entries: Vec<u32>,
}

impl CoverDominators {
    #[inline]
    pub(super) fn slice(&self, a: usize) -> &[u32] {
        let s = self.offsets[a] as usize;
        let e = self.offsets[a + 1] as usize;
        &self.entries[s..e]
    }
}

pub(super) fn try_compute_cover_dominators(
    cases: &[Vec<(u32, u32)>],
    base_coverage: &FlatBitMatrix,
    base_popcount: &[u32],
    best_case_for_sol: &[usize],
) -> Option<CoverDominators> {
    let solution_count = base_coverage.rows;
    if solution_count >= (1usize << 31) {
        return None;
    }
    let mut offsets = Vec::with_capacity(solution_count + 1);
    let mut entries = Vec::new();
    offsets.push(0);
    for a in 0..solution_count {
        let pa = base_popcount[a];
        if pa != 0 {
            let a_cov = base_coverage.row(a);
            let pivot = best_case_for_sol[a];
            for &(b_raw, _) in &cases[pivot] {
                let b = b_raw as usize;
                if a == b || base_popcount[b] < pa {
                    continue;
                }
                if words_subset(a_cov, base_coverage.row(b)) {
                    if entries.len() >= COVER_DOMINATOR_PAIR_BUDGET {
                        return None;
                    }
                    let strict_bit = u32::from(pa != base_popcount[b]) << 31;
                    entries.push(b_raw | strict_bit);
                }
            }
        }
        offsets.push(entries.len() as u32);
    }
    Some(CoverDominators { offsets, entries })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn threshold_static_active_candidates(
    cases: &[Vec<(u32, u32)>],
    base_coverage: Option<&FlatBitMatrix>,
    base_popcount: &[u32],
    best_case_for_sol: Option<&[usize]>,
    cover_dominators: Option<&CoverDominators>,
    threshold_data: &[QualityThresholdData],
    through: usize,
    stable_tie: bool,
) -> Vec<bool> {
    let solution_count = base_popcount.len();
    let mut active = vec![true; solution_count];
    if let Some(doms) = cover_dominators {
        for a in 0..solution_count {
            if base_popcount[a] == 0 {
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

    let base_coverage = base_coverage.expect("on-demand dominance requires base_coverage");
    let best_case_for_sol =
        best_case_for_sol.expect("on-demand dominance requires best_case_for_sol");
    for a in 0..solution_count {
        let pa = base_popcount[a];
        if pa == 0 {
            active[a] = false;
            continue;
        }
        let a_cov = base_coverage.row(a);
        let pivot = best_case_for_sol[a];
        for &(b_raw, _) in &cases[pivot] {
            let b = b_raw as usize;
            if a == b || base_popcount[b] < pa {
                continue;
            }
            if stable_tie && b >= a {
                continue;
            }
            let b_cov = base_coverage.row(b);
            if !words_subset(a_cov, b_cov) {
                continue;
            }
            let mut dominates = true;
            let mut strict = pa != base_popcount[b];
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

pub(super) struct ThresholdCoverKernel {
    pub(super) full: Vec<u64>,
    pub(super) base_case_candidates: Vec<Vec<u32>>,
    pub(super) solution_coverage: FlatBitMatrix,
    pub(super) candidates_by_size: Vec<(u32, u32)>,
    pub(super) sol_to_cases: Vec<Vec<u32>>,
}

pub(super) fn kernelize_base_cover_for_candidates(
    cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    active_candidate: &[bool],
) -> Option<ThresholdCoverKernel> {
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
    Some(ThresholdCoverKernel {
        full,
        base_case_candidates,
        solution_coverage,
        candidates_by_size,
        sol_to_cases,
    })
}

#[inline]
pub(super) fn choose_available_case_fast(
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
pub(super) fn top_available_gain_sum_and_max(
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
        return (t0.saturating_add(t1), t0);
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
        let mut sum = 0u64;
        for &v in &top[..slots] {
            sum += u64::from(v);
        }
        return (sum.min(u64::from(u32::MAX)) as u32, top[0]);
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
        let sum: u64 = top[..slots].iter().map(|&v| u64::from(v)).sum();
        (sum.min(u64::from(u32::MAX)) as u32, top[0])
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
pub(super) fn pair_overlap_weight_bounded(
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
pub(super) fn exact_pair_gain_bound(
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

pub(super) struct DynamicDominanceContext<'a> {
    pub(super) branches: &'a [(u32, u32, u32)],
    pub(super) uncovered: &'a [u64],
    pub(super) nz_words: &'a [usize],
    pub(super) solution_coverage: &'a FlatBitMatrix,
    pub(super) threshold_data: &'a [QualityThresholdData],
    pub(super) states: &'a [QualityThresholdState],
    pub(super) prior_frozen_len: &'a [usize],
    pub(super) selected: &'a [bool],
    pub(super) excluded: &'a [bool],
    pub(super) stable_tie: bool,
}

pub(super) fn dynamic_branch_dominated(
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
        for (index, (data, state)) in context
            .threshold_data
            .iter()
            .zip(context.states)
            .enumerate()
        {
            if index < context.prior_frozen_len.len()
                && context.prior_frozen_len[index] != usize::MAX
            {
                continue;
            }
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
pub(super) fn threshold_count_for_selected(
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

pub(super) fn threshold_count_for_selected_weighted(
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

pub(super) fn optimistic_lex_completion_into(
    selected_ids: &[u32],
    active_ids: &[usize],
    selected: &[bool],
    excluded: &[bool],
    cover_size: usize,
    out: &mut Vec<u32>,
) -> bool {
    out.clear();
    out.extend_from_slice(selected_ids);
    for &id in active_ids {
        if out.len() >= cover_size {
            break;
        }
        if available_candidate(id, selected, excluded) {
            out.push(id as u32);
        }
    }
    if out.len() != cover_size {
        return false;
    }
    out.sort_unstable();
    true
}
