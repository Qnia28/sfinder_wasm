use super::bitmatrix::{MinimalRowScratch, set_bit, words_subset};
use crate::FastSet;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoverKernel {
    pub cases: Vec<Vec<u32>>,
    pub solution_ids: Vec<u32>,
    pub forced: Vec<u32>,
}

pub fn cover_kernel_csr(
    offsets: &[u32],
    ids: &[u32],
    solution_count: usize,
) -> Option<CoverKernel> {
    if offsets.is_empty() || offsets[0] != 0 || offsets[offsets.len() - 1] as usize != ids.len() {
        return None;
    }
    let row_count = offsets.len() - 1;
    if row_count == 0 {
        return Some(CoverKernel {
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
    cover_kernel_prepared(active_cases, solution_count)
}

/// Exact cover kernelization. Quality is intentionally
/// ignored, so callers must restore the original candidate universe before any
/// human-quality optimization.
pub fn cover_kernel(raw_cases: &[Vec<u32>], solution_count: usize) -> Option<CoverKernel> {
    if raw_cases.is_empty() {
        return Some(CoverKernel {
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
    cover_kernel_prepared(active_cases, solution_count)
}

fn cover_kernel_prepared(
    mut active_cases: Vec<(usize, Vec<u32>)>,
    solution_count: usize,
) -> Option<CoverKernel> {
    let mut active_solutions = vec![true; solution_count];
    let mut forced = Vec::<u32>::new();
    let mut forced_flag = vec![false; solution_count];

    let mut coverage = Vec::<u64>::new();
    let mut coverage_counts = vec![0usize; solution_count];
    let mut row_dominance = MinimalRowScratch::new(solution_count);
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

        // Case dominance on unique rows. `active_cases` stays in ascending
        // original order, so the index tie-break equals the original tie-break.
        let mut keep = vec![false; active_cases.len()];
        let dom_removed = row_dominance.mark_minimal(
            &active_cases,
            |case| case.1.as_slice(),
            (0..active_cases.len()).collect(),
            &mut keep,
        );
        if dom_removed {
            changed = true;
            active_cases = active_cases
                .into_iter()
                .enumerate()
                .filter_map(|(index, entry)| keep[index].then_some(entry))
                .collect();
        }

        // Candidate dominance on the remaining unweighted cases. Any dominator `b`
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
                if a == b
                    || !active_solutions[b]
                    || remove[b]
                    || coverage_counts[a] > coverage_counts[b]
                {
                    continue;
                }
                if words_subset(a_cov, &coverage[b * case_words..(b + 1) * case_words])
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
    Some(CoverKernel {
        cases,
        solution_ids,
        forced,
    })
}
