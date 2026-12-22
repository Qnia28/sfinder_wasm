use crate::FastMap;

use super::bitmatrix::{
    StaticCoverModel, compute_uncovered_nz, first_uncovered_case_nz, gain_uncovered_nz,
    greedy_cover, is_full, lower_bound_prunes, minimal_row_indices_u32, or_copy_into,
};
use super::{BoundedCoverResult, CoverResult};

pub(super) const DEFAULT_MAX_SIZE_MEMO_BYTES: usize = 512 * 1024 * 1024;
const MAX_HASH_TABLE_ALLOC_BYTES: u64 = 1024 * 1024 * 1024;

// wasm32 dlmalloc rounds a request plus one header word to an 8-byte boundary.
fn key_alloc_bytes(words: usize) -> u64 {
    ((words as u64 * 8 + 11) & !7).max(16)
}

fn buckets_for_capacity(capacity: usize) -> u64 {
    match capacity {
        0 => 0,
        1..=3 => 4,
        4..=7 => 8,
        _ => (capacity as u64 * 8 / 7).next_power_of_two(),
    }
}

fn table_alloc_bytes(buckets: u64) -> u64 {
    if buckets == 0 {
        return 0;
    }
    // One control byte per bucket and a trailing wasm32 control group.
    buckets * (size_of::<(Vec<u64>, usize)>() as u64 + 1) + 8
}

pub(super) struct SizeSearch<'a> {
    covered_buffers: Vec<Vec<u64>>,
    branches_scratch: Vec<(u32, u32)>,
    nz_scratch: Vec<usize>,
    model: &'a StaticCoverModel,
    pub(super) best_count: usize,
    best_selected: Vec<u32>,
    pub(super) best_depth_by_covered: FastMap<Vec<u64>, usize>,
    pub(super) searched_states: u64,
    state_budget: Option<u64>,
    budget_exceeded: bool,
    max_memo_bytes: usize,
    pub(super) memo_full: bool,
}

impl<'a> SizeSearch<'a> {
    pub(super) fn new(
        model: &'a StaticCoverModel,
        best_selected: Vec<u32>,
        state_budget: Option<u64>,
        max_memo_bytes: usize,
    ) -> Self {
        Self {
            covered_buffers: Vec::new(),
            branches_scratch: Vec::new(),
            nz_scratch: Vec::new(),
            model,
            best_count: best_selected.len(),
            best_selected,
            best_depth_by_covered: FastMap::default(),
            searched_states: 0,
            state_budget,
            budget_exceeded: false,
            max_memo_bytes,
            memo_full: false,
        }
    }

    fn can_insert_memo(&self) -> bool {
        let len = self.best_depth_by_covered.len();
        let capacity = self.best_depth_by_covered.capacity();
        let buckets = buckets_for_capacity(capacity);
        let keys = (len as u64 + 1) * key_alloc_bytes(self.model.full.len());
        let current = keys + table_alloc_bytes(buckets);
        if len < capacity {
            return current <= self.max_memo_bytes as u64;
        }
        // Rehashing keeps both tables alive, but moves the keys without cloning them.
        let next = table_alloc_bytes((buckets * 2).max(4));
        next <= MAX_HASH_TABLE_ALLOC_BYTES && current + next <= self.max_memo_bytes as u64
    }

    pub(super) fn run(&mut self, covered: &[u64], selected: &mut Vec<u32>) {
        if self.budget_exceeded {
            return;
        }
        if let Some(limit) = self.state_budget
            && self.searched_states >= limit
        {
            self.budget_exceeded = true;
            return;
        }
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
        if let Some(previous) = self.best_depth_by_covered.get_mut(covered) {
            if *previous <= depth {
                return;
            }
            *previous = depth;
        } else if !self.memo_full {
            if self.can_insert_memo() {
                self.best_depth_by_covered.insert(covered.to_vec(), depth);
            } else {
                // Losing a memo entry only costs repeat work; it cannot prove a bound.
                self.memo_full = true;
            }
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
            or_copy_into(
                &mut next,
                covered,
                self.model.solution_coverage.row(solution as usize),
            );
            selected.push(solution);
            self.run(&next, selected);
            self.covered_buffers.push(next);
            selected.pop();
            if self.budget_exceeded {
                break;
            }
        }
        self.branches_scratch.truncate(b_start);
    }
}

/// Exact minimum-size set cover without quality enumeration.
pub fn solve_cover_size(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
) -> Option<CoverResult> {
    match solve_cover_size_bounded(raw_cases, solution_count, None)? {
        BoundedCoverResult::Proven(result) => Some(result),
        BoundedCoverResult::BudgetExceeded(_) => unreachable!(),
    }
}

pub fn solve_cover_size_bounded(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    state_budget: Option<u64>,
) -> Option<BoundedCoverResult> {
    solve_cover_size_with_limits(
        raw_cases,
        solution_count,
        state_budget,
        DEFAULT_MAX_SIZE_MEMO_BYTES,
    )
}

pub(super) fn solve_cover_size_with_limits(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    state_budget: Option<u64>,
    max_memo_bytes: usize,
) -> Option<BoundedCoverResult> {
    if raw_cases.is_empty() {
        return Some(BoundedCoverResult::Proven(CoverResult {
            selected: Vec::new(),
            quality: Vec::new(),
            searched_states: 0,
        }));
    }
    if solution_count == 0 || raw_cases.iter().any(Vec::is_empty) {
        return None;
    }

    let mut id_rows = Vec::with_capacity(raw_cases.len());
    for case in raw_cases {
        let mut ids: Vec<u32> = case.iter().map(|&(solution, _)| solution).collect();
        ids.sort_unstable();
        ids.dedup();
        if ids
            .iter()
            .any(|&solution| solution as usize >= solution_count)
            || ids.is_empty()
        {
            return None;
        }
        id_rows.push(ids);
    }

    let kept = minimal_row_indices_u32(&id_rows, solution_count);
    let case_candidates: Vec<Vec<u32>> = kept.into_iter().map(|i| id_rows[i].clone()).collect();
    let model = StaticCoverModel::from_case_candidates(case_candidates, solution_count);

    let mut greedy = greedy_cover(&model.full, &model.solution_coverage)?;
    greedy.sort_unstable();
    let mut search = SizeSearch::new(&model, greedy, state_budget, max_memo_bytes);
    search.run(&vec![0u64; model.full.len()], &mut Vec::new());
    if search.budget_exceeded {
        return Some(BoundedCoverResult::BudgetExceeded(CoverResult {
            selected: Vec::new(),
            quality: Vec::new(),
            searched_states: search.searched_states,
        }));
    }
    Some(BoundedCoverResult::Proven(CoverResult {
        selected: search.best_selected,
        quality: Vec::new(),
        searched_states: search.searched_states,
    }))
}
