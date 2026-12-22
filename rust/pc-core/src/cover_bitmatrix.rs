use crate::FastSet;

#[derive(Clone, Debug)]
pub(super) struct FlatBitMatrix {
    pub(super) words: usize,
    pub(super) rows: usize,
    pub(super) data: Vec<u64>,
}

impl FlatBitMatrix {
    pub(super) fn new(rows: usize, words: usize) -> Self {
        Self {
            words,
            rows,
            data: vec![0u64; rows * words],
        }
    }

    #[inline]
    pub(super) fn row(&self, r: usize) -> &[u64] {
        let start = r * self.words;
        &self.data[start..start + self.words]
    }

    #[inline]
    pub(super) fn set_bit(&mut self, r: usize, col: usize) {
        self.data[r * self.words + (col >> 6)] |= 1u64 << (col & 63);
    }

    #[inline]
    pub(super) fn popcount(&self, r: usize) -> u32 {
        self.row(r).iter().map(|w| w.count_ones()).sum()
    }
}

#[cfg(test)]
#[inline]
pub(super) fn bit_is_set(words: &[u64], index: usize) -> bool {
    words[index >> 6] & (1u64 << (index & 63)) != 0
}

#[inline]
pub(super) fn set_bit(words: &mut [u64], index: usize) {
    words[index >> 6] |= 1u64 << (index & 63);
}

#[inline]
pub(super) fn clear_bit(words: &mut [u64], index: usize) {
    words[index >> 6] &= !(1u64 << (index & 63));
}

#[inline]
pub(super) fn or_into(dst: &mut [u64], src: &[u64]) {
    for (d, s) in dst.iter_mut().zip(src) {
        *d |= *s;
    }
}

#[inline]
pub(super) fn or_copy_into(dst: &mut Vec<u64>, base: &[u64], add: &[u64]) {
    dst.resize(base.len(), 0);
    for ((d, &b), &a) in dst.iter_mut().zip(base).zip(add) {
        *d = b | a;
    }
}

#[inline]
pub(super) fn is_full(covered: &[u64], full: &[u64]) -> bool {
    covered.iter().zip(full).all(|(a, b)| a == b)
}

#[inline]
pub(super) fn compute_uncovered(covered: &[u64], full: &[u64], out: &mut [u64]) -> usize {
    let mut rem = 0usize;
    for ((o, &c), &f) in out.iter_mut().zip(covered).zip(full) {
        let u = f & !c;
        *o = u;
        rem += u.count_ones() as usize;
    }
    rem
}

#[inline]
pub(super) fn gain_uncovered(coverage: &[u64], uncovered: &[u64]) -> u32 {
    coverage
        .iter()
        .zip(uncovered)
        .map(|(&s, &u)| (s & u).count_ones())
        .sum()
}

#[inline]
pub(super) fn compute_uncovered_nz(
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
pub(super) fn gain_uncovered_nz(coverage: &[u64], uncovered: &[u64], nz_words: &[usize]) -> u32 {
    let mut g = 0u32;
    for &w in nz_words {
        g += (coverage[w] & uncovered[w]).count_ones();
    }
    g
}

#[inline]
pub(super) fn covers_all_uncovered_nz(
    coverage: &[u64],
    uncovered: &[u64],
    nz_words: &[usize],
) -> bool {
    for &w in nz_words {
        let u = uncovered[w];
        if (coverage[w] & u) != u {
            return false;
        }
    }
    true
}

#[inline]
pub(super) fn first_uncovered_case_nz(uncovered: &[u64], nz_words: &[usize]) -> Option<usize> {
    let &w = nz_words.first()?;
    Some(w * 64 + uncovered[w].trailing_zeros() as usize)
}

// Exact equivalence to `remaining.div_ceil(max_gain) > max_slots`:
// returns true iff no candidate can cover at least `remaining.div_ceil(max_slots)` uncovered cases.
#[inline]
pub(super) fn lower_bound_prunes(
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
#[allow(clippy::too_many_arguments)]
pub(super) fn available_lower_bound_prunes(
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
pub(super) fn minimal_row_indices_u32(rows: &[Vec<u32>], solution_count: usize) -> Vec<usize> {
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

    let mut keep = vec![false; rows.len()];
    MinimalRowScratch::new(solution_count).mark_minimal(rows, Vec::as_slice, unique, &mut keep);
    (0..rows.len()).filter(|&i| keep[i]).collect()
}

// Reusable buffers for inclusion-minimal row marking. `stamp` persists across
// calls so repeated passes never need to clear `mark`.
pub(super) struct MinimalRowScratch {
    cand_freq: Vec<u32>,
    kept_by_rep: Vec<Vec<usize>>,
    mark: Vec<u32>,
    stamp: u32,
}

impl MinimalRowScratch {
    pub(super) fn new(solution_count: usize) -> Self {
        Self {
            cand_freq: vec![0u32; solution_count],
            kept_by_rep: vec![Vec::new(); solution_count],
            mark: vec![0u32; solution_count],
            stamp: 0,
        }
    }

    // `order` must name unique, non-empty rows. Rows are visited by ascending
    // (len, index), so equal-length ties resolve in original row order.
    // Sets `keep[index]` for every non-dominated row; returns whether any row
    // in `order` was dominated.
    pub(super) fn mark_minimal<R>(
        &mut self,
        rows: &[R],
        ids_of: impl Fn(&R) -> &[u32],
        mut order: Vec<usize>,
        keep: &mut [bool],
    ) -> bool {
        self.cand_freq.fill(0);
        for &index in &order {
            for &id in ids_of(&rows[index]) {
                self.cand_freq[id as usize] += 1;
            }
        }
        for bucket in &mut self.kept_by_rep {
            bucket.clear();
        }
        order.sort_unstable_by_key(|&index| (ids_of(&rows[index]).len(), index));

        let mut any_dominated = false;
        for index in order {
            let row = ids_of(&rows[index]);
            self.stamp = self.stamp.wrapping_add(1);
            if self.stamp == 0 {
                self.mark.fill(0);
                self.stamp = 1;
            }
            for &id in row {
                self.mark[id as usize] = self.stamp;
            }
            let mut dominated = false;
            'check: for &id in row {
                for &prior in &self.kept_by_rep[id as usize] {
                    if ids_of(&rows[prior])
                        .iter()
                        .all(|&x| self.mark[x as usize] == self.stamp)
                    {
                        dominated = true;
                        break 'check;
                    }
                }
            }
            if dominated {
                any_dominated = true;
            } else {
                keep[index] = true;
                let mut rep = row[0] as usize;
                let mut rep_freq = self.cand_freq[rep];
                for &id in &row[1..] {
                    let f = self.cand_freq[id as usize];
                    if f < rep_freq {
                        rep = id as usize;
                        rep_freq = f;
                    }
                }
                self.kept_by_rep[rep].push(index);
            }
        }
        any_dominated
    }
}

pub(super) fn minimal_active_id_rows(
    normalized: &[Vec<(u32, u32)>],
    solution_count: usize,
) -> Vec<Vec<u32>> {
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
pub(super) struct StaticCoverModel {
    pub(super) full: Vec<u64>,
    pub(super) case_offsets: Vec<u32>,
    pub(super) case_ids: Vec<u32>,
    pub(super) solution_coverage: FlatBitMatrix,
    pub(super) candidates_by_size: Vec<(u32, u32)>,
}

impl StaticCoverModel {
    pub(super) fn from_case_candidates(
        mut case_candidates: Vec<Vec<u32>>,
        solution_count: usize,
    ) -> Self {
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
    pub(super) fn case_slice(&self, case: usize) -> &[u32] {
        let start = self.case_offsets[case] as usize;
        let end = self.case_offsets[case + 1] as usize;
        &self.case_ids[start..end]
    }
}

pub(super) fn greedy_cover(full: &[u64], solution_coverage: &FlatBitMatrix) -> Option<Vec<u32>> {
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

#[inline]
pub(super) fn words_subset(a: &[u64], b: &[u64]) -> bool {
    a.iter().zip(b).all(|(&a, &b)| a & !b == 0)
}

pub(super) fn quality_candidate_dominance_mask(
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

pub(super) fn normalize_quality_cases(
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

#[inline]
pub(super) fn available_candidate(id: usize, selected: &[bool], excluded: &[bool]) -> bool {
    !selected[id] && !excluded[id]
}
