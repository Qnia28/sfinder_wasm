use crate::FastSet;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PrimaryKernelResult {
    pub cases: Vec<Vec<u32>>,
    pub solution_ids: Vec<u32>,
    pub forced: Vec<u32>,
}

#[inline]
fn words_subset_u64(a: &[u64], b: &[u64]) -> bool {
    a.iter().zip(b).all(|(a, b)| a & !b == 0)
}

#[inline]
fn set_bit(words: &mut [u64], index: usize) {
    words[index >> 6] |= 1u64 << (index & 63);
}

pub fn exact_primary_cardinality_kernel_csr(
    offsets: &[u32],
    ids: &[u32],
    solution_count: usize,
) -> Option<PrimaryKernelResult> {
    if offsets.is_empty() || offsets[0] != 0 || offsets[offsets.len() - 1] as usize != ids.len() {
        return None;
    }
    let row_count = offsets.len() - 1;
    if row_count == 0 {
        return Some(PrimaryKernelResult {
            cases: Vec::new(),
            solution_ids: (0..solution_count as u32).collect(),
            forced: Vec::new(),
        });
    }
    if solution_count == 0 {
        return None;
    }
    let mut active_cases: Vec<(usize, Vec<u32>)> = Vec::with_capacity(row_count);
    for r in 0..row_count {
        let start = offsets[r] as usize;
        let end = offsets[r + 1] as usize;
        if start > end || end > ids.len() {
            return None;
        }
        let mut row = ids[start..end].to_vec();
        if row.len() > 1 && row.windows(2).any(|w| w[0] >= w[1]) {
            row.sort_unstable();
            row.dedup();
        }
        if row.is_empty() || row.iter().any(|&id| id as usize >= solution_count) {
            return None;
        }
        active_cases.push((r, row));
    }
    exact_primary_cardinality_kernel_prepared(active_cases, solution_count)
}

/// Exact primary-cardinality kernelization. Secondary quality is intentionally
/// ignored, so callers must restore the original candidate universe before any
/// human-quality optimization.
pub fn exact_primary_cardinality_kernel(
    raw_cases: &[Vec<u32>],
    solution_count: usize,
) -> Option<PrimaryKernelResult> {
    if raw_cases.is_empty() {
        return Some(PrimaryKernelResult {
            cases: Vec::new(),
            solution_ids: (0..solution_count as u32).collect(),
            forced: Vec::new(),
        });
    }
    if solution_count == 0 {
        return None;
    }

    let mut active_cases: Vec<(usize, Vec<u32>)> = Vec::with_capacity(raw_cases.len());
    for (original, row) in raw_cases.iter().enumerate() {
        let mut ids = row.clone();
        if ids.len() > 1 && ids.windows(2).any(|w| w[0] >= w[1]) {
            ids.sort_unstable();
            ids.dedup();
        }
        if ids.is_empty() || ids.iter().any(|&id| id as usize >= solution_count) {
            return None;
        }
        active_cases.push((original, ids));
    }
    exact_primary_cardinality_kernel_prepared(active_cases, solution_count)
}

fn exact_primary_cardinality_kernel_prepared(
    mut active_cases: Vec<(usize, Vec<u32>)>,
    solution_count: usize,
) -> Option<PrimaryKernelResult> {
    let mut active_solutions = vec![true; solution_count];
    let mut forced = Vec::<u32>::new();
    let mut forced_flag = vec![false; solution_count];

    let mut coverage = Vec::<u64>::new();
    let mut coverage_counts = vec![0usize; solution_count];
    let mut mark = vec![0u32; solution_count];
    let mut stamp = 0u32;
    let mut cand_freq = vec![0u32; solution_count];
    let mut kept_by_rep: Vec<Vec<usize>> = vec![Vec::new(); solution_count];
    let mut best_case_for_sol = vec![usize::MAX; solution_count];
    let mut best_case_len_for_sol = vec![usize::MAX; solution_count];

    loop {
        let mut changed = false;
        let mut next_cases = Vec::with_capacity(active_cases.len());
        for (original, row) in active_cases.into_iter() {
            if row.iter().any(|&id| forced_flag[id as usize]) {
                changed = true;
                continue;
            }
            let ids: Vec<u32> = row
                .into_iter()
                .filter(|&id| active_solutions[id as usize])
                .collect();
            if ids.is_empty() {
                return None;
            }
            next_cases.push((original, ids));
        }
        active_cases = next_cases;
        if active_cases.is_empty() {
            break;
        }

        let mut singleton_ids = Vec::new();
        for (_, row) in &active_cases {
            if row.len() == 1 {
                let id = row[0] as usize;
                if active_solutions[id] && !forced_flag[id] {
                    forced_flag[id] = true;
                    singleton_ids.push(id as u32);
                }
            }
        }
        if !singleton_ids.is_empty() {
            singleton_ids.sort_unstable();
            singleton_ids.dedup();
            for id in singleton_ids {
                active_solutions[id as usize] = false;
                forced.push(id);
            }
            continue;
        }

        // Exact duplicate row elimination first so dominance runs only on unique rows.
        let before_dedup = active_cases.len();
        let mut keep_unique = vec![false; before_dedup];
        let mut unique_count = 0usize;
        {
            let mut seen_rows: FastSet<&[u32]> = FastSet::default();
            seen_rows.reserve(before_dedup);
            for (idx, (_, row)) in active_cases.iter().enumerate() {
                if seen_rows.insert(row.as_slice()) {
                    keep_unique[idx] = true;
                    unique_count += 1;
                }
            }
        }
        if unique_count < before_dedup {
            changed = true;
            let mut idx = 0usize;
            active_cases.retain(|_| {
                let k = keep_unique[idx];
                idx += 1;
                k
            });
        }

        // Case dominance via rarest-candidate inverted index + O(1) stamp check:
        // a kept subset `prior` of `case` must have its representative candidate
        // present in `case`. Processing by ascending (len, original) guarantees
        // identical minimal rows in identical order.
        cand_freq.fill(0);
        for (_, row) in &active_cases {
            for &id in row {
                cand_freq[id as usize] += 1;
            }
        }
        for bucket in &mut kept_by_rep {
            bucket.clear();
        }
        let mut order: Vec<usize> = (0..active_cases.len()).collect();
        order.sort_unstable_by_key(|&case| (active_cases[case].1.len(), active_cases[case].0));
        let mut keep = vec![false; active_cases.len()];
        let mut dom_removed = false;
        for case in order {
            let row = &active_cases[case].1;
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
                    if active_cases[prior]
                        .1
                        .iter()
                        .all(|&x| mark[x as usize] == stamp)
                    {
                        dominated = true;
                        break 'check;
                    }
                }
            }
            if dominated {
                dom_removed = true;
            } else {
                keep[case] = true;
                let mut rep = row[0] as usize;
                let mut rep_freq = cand_freq[rep];
                for &id in &row[1..] {
                    let f = cand_freq[id as usize];
                    if f < rep_freq {
                        rep = id as usize;
                        rep_freq = f;
                    }
                }
                kept_by_rep[rep].push(case);
            }
        }
        if dom_removed {
            changed = true;
            active_cases = active_cases
                .into_iter()
                .enumerate()
                .filter_map(|(index, entry)| keep[index].then_some(entry))
                .collect();
        }

        // Candidate dominance on the remaining primary cases. Any dominator `b`
        // of `a` must cover `a`'s sparsest active case, narrowing the inner scan
        // from all active candidates to that single case's candidate list.
        let case_words = active_cases.len().div_ceil(64);
        coverage.clear();
        coverage.resize(solution_count.checked_mul(case_words)?, 0);
        coverage_counts.fill(0);
        best_case_for_sol.fill(usize::MAX);
        best_case_len_for_sol.fill(usize::MAX);
        for (case, (_, row)) in active_cases.iter().enumerate() {
            let rlen = row.len();
            for &id in row {
                let id = id as usize;
                if active_solutions[id] {
                    set_bit(&mut coverage[id * case_words..(id + 1) * case_words], case);
                    coverage_counts[id] += 1;
                    if rlen < best_case_len_for_sol[id] {
                        best_case_len_for_sol[id] = rlen;
                        best_case_for_sol[id] = case;
                    }
                }
            }
        }
        let mut remove = vec![false; solution_count];
        for a in 0..solution_count {
            if !active_solutions[a] || remove[a] {
                continue;
            }
            if coverage_counts[a] == 0 {
                remove[a] = true;
                continue;
            }
            let pivot_case = best_case_for_sol[a];
            let a_cov = &coverage[a * case_words..(a + 1) * case_words];
            for &b_u32 in &active_cases[pivot_case].1 {
                let b = b_u32 as usize;
                if a == b || !active_solutions[b] || remove[b] || coverage_counts[a] > coverage_counts[b] {
                    continue;
                }
                if words_subset_u64(a_cov, &coverage[b * case_words..(b + 1) * case_words])
                    && (coverage_counts[a] != coverage_counts[b] || a > b)
                {
                    remove[a] = true;
                    break;
                }
            }
        }
        if remove.iter().any(|&value| value) {
            for id in 0..solution_count {
                if remove[id] {
                    active_solutions[id] = false;
                }
            }
            changed = true;
        }

        if !changed {
            break;
        }
    }

    forced.sort_unstable();
    forced.dedup();
    let solution_ids: Vec<u32> = (0..solution_count)
        .filter(|&id| active_solutions[id])
        .map(|id| id as u32)
        .collect();
    let mut remap = vec![usize::MAX; solution_count];
    for (local, &original) in solution_ids.iter().enumerate() {
        remap[original as usize] = local;
    }
    let mut cases = Vec::with_capacity(active_cases.len());
    for (_, row) in active_cases {
        let ids: Vec<u32> = row
            .into_iter()
            .filter(|&id| active_solutions[id as usize])
            .map(|id| remap[id as usize] as u32)
            .collect();
        if ids.is_empty() {
            return None;
        }
        cases.push(ids);
    }
    Some(PrimaryKernelResult {
        cases,
        solution_ids,
        forced,
    })
}
