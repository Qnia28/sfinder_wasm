use crate::FastMap;

use super::CoverResult;
use super::bitmatrix::{
    StaticCoverModel, compute_uncovered_nz, first_uncovered_case_nz, gain_uncovered_nz,
    greedy_cover, is_full, lower_bound_prunes, minimal_row_indices_u32, or_copy_into,
};

pub(super) struct SizeSearch<'a> {
    pub(super) covered_buffers: Vec<Vec<u64>>,
    pub(super) branches_scratch: Vec<(u32, u32)>,
    pub(super) nz_scratch: Vec<usize>,
    pub(super) model: &'a StaticCoverModel,
    pub(super) best_count: usize,
    pub(super) best_selected: Vec<u32>,
    pub(super) best_depth_by_covered: FastMap<Vec<u64>, usize>,
    pub(super) searched_states: u64,
}

impl SizeSearch<'_> {
    pub(super) fn run(&mut self, covered: &[u64], selected: &mut Vec<u32>) {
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


/// Exact minimum-size set cover without quality enumeration.
pub fn solve_cover_size(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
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
    let mut search = SizeSearch {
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
    Some(CoverResult {
        selected: search.best_selected,
        quality: Vec::new(),
        searched_states: search.searched_states,
    })
}

