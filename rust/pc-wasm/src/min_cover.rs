use crate::{raw_input_slice, state::WasmSolver};
use pc_core::min_cover::{
    BoundedQualityResult, exact_minimum_cardinality_cover, exact_minimum_cover,
    exact_primary_cardinality_kernel, exact_quality_cover_at_count_bounded,
    exact_quality_cover_at_count_progress_bounded,
    exact_quality_cover_at_count_integrated_bounded,
    exact_quality_cover_at_count_integrated_dominance_bounded,
    exact_quality_cover_at_count_integrated_partitioned_bounded,
    exact_quality_cover_at_count_with_locked_prefix,
    refine_minimum_cover_quality_csr,
};

unsafe fn raw_cover_csr<'a>(
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
) -> Option<(&'a [u32], &'a [u32])> {
    let offset_count = (case_count as usize).checked_add(1)?;
    let offsets = unsafe { raw_input_slice(offsets_ptr, offset_count)? };
    let ids = unsafe { raw_input_slice(ids_ptr, entry_count as usize)? };
    if offsets.first().copied() != Some(0)
        || offsets.last().copied() != Some(entry_count)
        || offsets.windows(2).any(|w| w[0] > w[1])
        || ids.iter().any(|&id| id >= solution_count)
    {
        return None;
    }
    Some((offsets, ids))
}

unsafe fn raw_cover_cases(
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    quality_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
) -> Option<Vec<Vec<(u32, u32)>>> {
    let (offsets, ids) =
        unsafe { raw_cover_csr(offsets_ptr, case_count, ids_ptr, entry_count, solution_count)? };
    let qualities = if quality_ptr.is_null() {
        None
    } else {
        Some(unsafe { raw_input_slice(quality_ptr, ids.len())? })
    };
    Some(
        offsets
            .windows(2)
            .map(|row| {
                (row[0] as usize..row[1] as usize)
                    .map(|i| (ids[i], qualities.map_or(0, |q| q[i])))
                    .collect()
            })
            .collect(),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_primary_kernelize(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
) -> u32 {
    if ptr.is_null() {
        return u32::MAX;
    }
    let Some((offsets, ids)) =
        (unsafe { raw_cover_csr(offsets_ptr, case_count, ids_ptr, entry_count, solution_count) })
    else {
        return u32::MAX;
    };
    let cases: Vec<_> = offsets
        .windows(2)
        .map(|row| ids[row[0] as usize..row[1] as usize].to_vec())
        .collect();
    let Some(kernel) = exact_primary_cardinality_kernel(&cases, solution_count as usize) else {
        return u32::MAX;
    };
    let solver = unsafe { &mut *ptr };
    solver.primary_kernel_offsets.clear();
    solver.primary_kernel_ids.clear();
    solver.primary_kernel_solution_ids = kernel.solution_ids;
    solver.primary_kernel_forced = kernel.forced;
    solver
        .primary_kernel_offsets
        .reserve(kernel.cases.len() + 1);
    solver.primary_kernel_offsets.push(0);
    for row in kernel.cases {
        solver.primary_kernel_ids.extend(row);
        solver
            .primary_kernel_offsets
            .push(solver.primary_kernel_ids.len() as u32);
    }
    (solver.primary_kernel_offsets.len().saturating_sub(1)) as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_primary_kernel_case_count(ptr: *const WasmSolver) -> u32 {
    if ptr.is_null() {
        return 0;
    }
    unsafe { (&*ptr).primary_kernel_offsets.len().saturating_sub(1) as u32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_primary_kernel_entry_count(ptr: *const WasmSolver) -> u32 {
    if ptr.is_null() {
        return 0;
    }
    unsafe { (&*ptr).primary_kernel_ids.len() as u32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_primary_kernel_solution_count(ptr: *const WasmSolver) -> u32 {
    if ptr.is_null() {
        return 0;
    }
    unsafe { (&*ptr).primary_kernel_solution_ids.len() as u32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_primary_kernel_forced_count(ptr: *const WasmSolver) -> u32 {
    if ptr.is_null() {
        return 0;
    }
    unsafe { (&*ptr).primary_kernel_forced.len() as u32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_primary_kernel_offsets_ptr(ptr: *const WasmSolver) -> *const u32 {
    if ptr.is_null() {
        return core::ptr::null();
    }
    unsafe { (&*ptr).primary_kernel_offsets.as_ptr() }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_primary_kernel_ids_ptr(ptr: *const WasmSolver) -> *const u32 {
    if ptr.is_null() {
        return core::ptr::null();
    }
    unsafe { (&*ptr).primary_kernel_ids.as_ptr() }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_primary_kernel_solution_ids_ptr(
    ptr: *const WasmSolver,
) -> *const u32 {
    if ptr.is_null() {
        return core::ptr::null();
    }
    unsafe { (&*ptr).primary_kernel_solution_ids.as_ptr() }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_primary_kernel_forced_ptr(ptr: *const WasmSolver) -> *const u32 {
    if ptr.is_null() {
        return core::ptr::null();
    }
    unsafe { (&*ptr).primary_kernel_forced.as_ptr() }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_min_cover_cardinality(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
) -> u32 {
    if ptr.is_null() {
        return u32::MAX;
    }
    let Some(cases) = (unsafe {
        raw_cover_cases(
            offsets_ptr,
            case_count,
            ids_ptr,
            core::ptr::null(),
            entry_count,
            solution_count,
        )
    }) else {
        return u32::MAX;
    };
    let solver = unsafe { &mut *ptr };
    solver.min_cover_selected.clear();
    solver.min_cover_quality.clear();
    solver.min_cover_searched_states = 0;
    let Some(result) = exact_minimum_cardinality_cover(&cases, solution_count as usize) else {
        return u32::MAX;
    };
    solver.min_cover_selected = result.selected;
    solver.min_cover_searched_states = result.searched_states;
    solver.min_cover_selected.len() as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_min_cover(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    quality_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
) -> u32 {
    if ptr.is_null() {
        return u32::MAX;
    }
    let Some(cases) = (unsafe {
        raw_cover_cases(offsets_ptr, case_count, ids_ptr, quality_ptr, entry_count, solution_count)
    }) else {
        return u32::MAX;
    };

    let solver = unsafe { &mut *ptr };
    solver.min_cover_selected.clear();
    solver.min_cover_quality.clear();
    solver.min_cover_searched_states = 0;
    let Some(result) = exact_minimum_cover(&cases, solution_count as usize) else {
        return u32::MAX;
    };
    solver.min_cover_selected = result.selected;
    solver.min_cover_quality = result.quality;
    solver.min_cover_searched_states = result.searched_states;
    solver.min_cover_selected.len() as u32
}

const MIN_COVER_ERROR: u32 = u32::MAX;
const MIN_COVER_BUDGET_EXCEEDED: u32 = u32::MAX - 1;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_min_cover_at_count_locked(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    quality_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
    exact_count: u32,
    seed_ptr: *const u32,
    seed_count: u32,
    locked_ptr: *const u32,
    locked_count: u32,
) -> u32 {
    if ptr.is_null() || seed_count != exact_count {
        return u32::MAX;
    }
    let Some(seed) = (unsafe { raw_input_slice(seed_ptr, seed_count as usize) }) else {
        return u32::MAX;
    };
    let Some(locked) = (unsafe { raw_input_slice(locked_ptr, locked_count as usize) }) else {
        return u32::MAX;
    };
    if seed.iter().any(|&id| id >= solution_count) {
        return u32::MAX;
    }
    let Some(cases) = (unsafe {
        raw_cover_cases(offsets_ptr, case_count, ids_ptr, quality_ptr, entry_count, solution_count)
    }) else {
        return u32::MAX;
    };
    let solver = unsafe { &mut *ptr };
    solver.min_cover_selected.clear();
    solver.min_cover_quality.clear();
    solver.min_cover_searched_states = 0;
    let Some(result) = exact_quality_cover_at_count_with_locked_prefix(
        &cases,
        solution_count as usize,
        exact_count as usize,
        seed,
        locked,
    ) else {
        return u32::MAX;
    };
    solver.min_cover_selected = result.selected;
    solver.min_cover_quality = result.quality;
    solver.min_cover_searched_states = result.searched_states;
    solver.min_cover_selected.len() as u32
}

#[allow(clippy::too_many_arguments)]
unsafe fn solver_min_cover_at_count_bounded_impl(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    quality_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
    exact_count: u32,
    seed_ptr: *const u32,
    seed_count: u32,
    state_budget: u32,
    collect_progress: bool,
) -> u32 {
    if !ptr.is_null() {
        unsafe { &mut *ptr }.min_cover_proven_prefix.clear();
    }
    if ptr.is_null() || seed_count != exact_count {
        return MIN_COVER_ERROR;
    }
    let Some(seed) = (unsafe { raw_input_slice(seed_ptr, seed_count as usize) }) else {
        return MIN_COVER_ERROR;
    };
    if seed.iter().any(|&id| id >= solution_count) {
        return MIN_COVER_ERROR;
    }
    let Some(cases) = (unsafe {
        raw_cover_cases(offsets_ptr, case_count, ids_ptr, quality_ptr, entry_count, solution_count)
    }) else {
        return MIN_COVER_ERROR;
    };
    let solver = unsafe { &mut *ptr };
    solver.min_cover_selected.clear();
    solver.min_cover_quality.clear();
    solver.min_cover_searched_states = 0;
    let budget = (state_budget != 0).then_some(state_budget as u64);
    let outcome = if collect_progress {
        exact_quality_cover_at_count_progress_bounded(
            &cases, solution_count as usize, exact_count as usize, seed, budget,
        )
    } else {
        exact_quality_cover_at_count_bounded(
            &cases, solution_count as usize, exact_count as usize, seed, budget,
        ).map(|result| (result, Vec::new()))
    };
    let Some((result, prefix)) = outcome else {
        return MIN_COVER_ERROR;
    };
    solver.min_cover_proven_prefix = prefix;
    let (completed, result) = match result {
        BoundedQualityResult::Exact(result) => (true, result),
        BoundedQualityResult::BudgetExceeded(result) => (false, result),
    };
    solver.min_cover_selected = result.selected;
    solver.min_cover_quality = result.quality;
    solver.min_cover_searched_states = result.searched_states;
    if completed {
        solver.min_cover_selected.len() as u32
    } else {
        MIN_COVER_BUDGET_EXCEEDED
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_min_cover_at_count_bounded(
    ptr: *mut WasmSolver, offsets_ptr: *const u32, case_count: u32,
    ids_ptr: *const u32, quality_ptr: *const u32, entry_count: u32,
    solution_count: u32, exact_count: u32, seed_ptr: *const u32,
    seed_count: u32, state_budget: u32,
) -> u32 {
    unsafe { solver_min_cover_at_count_bounded_impl(
        ptr, offsets_ptr, case_count, ids_ptr, quality_ptr, entry_count,
        solution_count, exact_count, seed_ptr, seed_count, state_budget, false,
    ) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_min_cover_at_count_progress_bounded(
    ptr: *mut WasmSolver, offsets_ptr: *const u32, case_count: u32,
    ids_ptr: *const u32, quality_ptr: *const u32, entry_count: u32,
    solution_count: u32, exact_count: u32, seed_ptr: *const u32,
    seed_count: u32, state_budget: u32,
) -> u32 {
    unsafe { solver_min_cover_at_count_bounded_impl(
        ptr, offsets_ptr, case_count, ids_ptr, quality_ptr, entry_count,
        solution_count, exact_count, seed_ptr, seed_count, state_budget, true,
    ) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_min_cover_proven_prefix_len(ptr: *const WasmSolver) -> u32 {
    if ptr.is_null() { return 0; }
    unsafe { &*ptr }.min_cover_proven_prefix.len() as u32
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_min_cover_proven_prefix(ptr: *const WasmSolver, index: u32) -> u32 {
    if ptr.is_null() { return u32::MAX; }
    unsafe { &*ptr }.min_cover_proven_prefix.get(index as usize).copied().unwrap_or(u32::MAX)
}

#[allow(clippy::too_many_arguments)]
unsafe fn solver_min_cover_at_count_integrated_bounded_impl(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    quality_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
    exact_count: u32,
    seed_ptr: *const u32,
    seed_count: u32,
    state_budget: u32,
    candidate_dominance: bool,
    partition_siblings: bool,
) -> u32 {
    if ptr.is_null() || seed_count != exact_count {
        return MIN_COVER_ERROR;
    }
    let Some(seed) = (unsafe { raw_input_slice(seed_ptr, seed_count as usize) }) else {
        return MIN_COVER_ERROR;
    };
    if seed.iter().any(|&id| id >= solution_count) {
        return MIN_COVER_ERROR;
    }
    let Some(cases) = (unsafe {
        raw_cover_cases(offsets_ptr, case_count, ids_ptr, quality_ptr, entry_count, solution_count)
    }) else {
        return MIN_COVER_ERROR;
    };
    let solver = unsafe { &mut *ptr };
    solver.min_cover_selected.clear();
    solver.min_cover_quality.clear();
    solver.min_cover_searched_states = 0;
    let budget = (state_budget != 0).then_some(state_budget as u64);
    let result = if partition_siblings {
        exact_quality_cover_at_count_integrated_partitioned_bounded(
            &cases,
            solution_count as usize,
            exact_count as usize,
            seed,
            budget,
        )
    } else if candidate_dominance {
        exact_quality_cover_at_count_integrated_dominance_bounded(
            &cases,
            solution_count as usize,
            exact_count as usize,
            seed,
            budget,
        )
    } else {
        exact_quality_cover_at_count_integrated_bounded(
            &cases,
            solution_count as usize,
            exact_count as usize,
            seed,
            budget,
        )
    };
    let Some(result) = result else {
        return MIN_COVER_ERROR;
    };
    let (completed, result) = match result {
        BoundedQualityResult::Exact(result) => (true, result),
        BoundedQualityResult::BudgetExceeded(result) => (false, result),
    };
    solver.min_cover_selected = result.selected;
    solver.min_cover_quality = result.quality;
    solver.min_cover_searched_states = result.searched_states;
    if completed {
        solver.min_cover_selected.len() as u32
    } else {
        MIN_COVER_BUDGET_EXCEEDED
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_min_cover_at_count_integrated_bounded(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    quality_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
    exact_count: u32,
    seed_ptr: *const u32,
    seed_count: u32,
    state_budget: u32,
) -> u32 {
    unsafe {
        solver_min_cover_at_count_integrated_bounded_impl(
            ptr,
            offsets_ptr,
            case_count,
            ids_ptr,
            quality_ptr,
            entry_count,
            solution_count,
            exact_count,
            seed_ptr,
            seed_count,
            state_budget,
            false,
            false,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_min_cover_at_count_integrated_dominance_bounded(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    quality_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
    exact_count: u32,
    seed_ptr: *const u32,
    seed_count: u32,
    state_budget: u32,
) -> u32 {
    unsafe {
        solver_min_cover_at_count_integrated_bounded_impl(
            ptr,
            offsets_ptr,
            case_count,
            ids_ptr,
            quality_ptr,
            entry_count,
            solution_count,
            exact_count,
            seed_ptr,
            seed_count,
            state_budget,
            true,
            false,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_min_cover_at_count_integrated_partitioned_bounded(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    quality_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
    exact_count: u32,
    seed_ptr: *const u32,
    seed_count: u32,
    state_budget: u32,
) -> u32 {
    unsafe {
        solver_min_cover_at_count_integrated_bounded_impl(
            ptr,
            offsets_ptr,
            case_count,
            ids_ptr,
            quality_ptr,
            entry_count,
            solution_count,
            exact_count,
            seed_ptr,
            seed_count,
            state_budget,
            false,
            true,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_min_cover_selected(ptr: *mut WasmSolver, index: u32) -> u32 {
    if ptr.is_null() {
        return u32::MAX;
    }
    unsafe { &*ptr }
        .min_cover_selected
        .get(index as usize)
        .copied()
        .unwrap_or(u32::MAX)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_min_cover_quality_len(ptr: *mut WasmSolver) -> u32 {
    if ptr.is_null() {
        0
    } else {
        unsafe { &*ptr }.min_cover_quality.len() as u32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_min_cover_quality(ptr: *mut WasmSolver, index: u32) -> u32 {
    if ptr.is_null() {
        return 0;
    }
    unsafe { &*ptr }
        .min_cover_quality
        .get(index as usize)
        .copied()
        .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_min_cover_searched_states(ptr: *mut WasmSolver) -> u64 {
    if ptr.is_null() {
        0
    } else {
        unsafe { &*ptr }.min_cover_searched_states
    }
}

#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_refine_2x2(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    quality_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
    seed_ptr: *const u32,
    seed_count: u32,
    max_passes: u32,
) -> u32 {
    if ptr.is_null() {
        return u32::MAX;
    }
    let Some((offsets, ids)) =
        (unsafe { raw_cover_csr(offsets_ptr, case_count, ids_ptr, entry_count, solution_count) })
    else {
        return u32::MAX;
    };
    let Some(qualities) = (unsafe { raw_input_slice(quality_ptr, entry_count as usize) }) else {
        return u32::MAX;
    };
    let Some(seed) = (unsafe { raw_input_slice(seed_ptr, seed_count as usize) }) else {
        return u32::MAX;
    };
    let solver = unsafe { &mut *ptr };
    solver.min_cover_selected.clear();
    solver.min_cover_quality.clear();
    let Some((selected, quality, passes)) = refine_minimum_cover_quality_csr(
        offsets,
        ids,
        qualities,
        solution_count as usize,
        seed,
        max_passes as usize,
    ) else {
        return u32::MAX;
    };
    solver.min_cover_selected = selected;
    solver.min_cover_quality = quality;
    passes
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ptr::null;

    #[test]
    fn empty_cover_accepts_an_empty_seed_and_replaces_previous_results() {
        let mut solver = WasmSolver::new(2);
        let ptr = &raw mut solver;
        let offsets = [0, 1];
        let ids = [0];
        let qualities = [3];
        let empty_offsets = [0];
        let empty_ids: [u32; 0] = [];

        unsafe {
            assert_eq!(
                solver_min_cover(ptr, offsets.as_ptr(), 1, ids.as_ptr(), qualities.as_ptr(), 1, 1),
                1
            );
            assert_eq!(solver_min_cover_selected(ptr, 0), 0);
            assert_eq!(solver_min_cover_quality_len(ptr), 1);
            assert_eq!(
                solver_min_cover_at_count_locked(
                    ptr, empty_offsets.as_ptr(), 0, empty_ids.as_ptr(), null(), 0, 1,
                    0, null(), 0, null(), 0,
                ),
                0
            );
            assert_eq!(solver_min_cover_selected(ptr, 0), u32::MAX);
            assert_eq!(solver_min_cover_quality_len(ptr), 0);
            assert_eq!(solver_min_cover_searched_states(ptr), 0);

            assert_eq!(
                solver_min_cover_at_count_progress_bounded(
                    ptr, empty_offsets.as_ptr(), 0, empty_ids.as_ptr(), null(), 0, 1,
                    0, null(), 0, 0,
                ),
                0
            );
            assert_eq!(solver_min_cover_proven_prefix_len(ptr), 0);
            assert_eq!(
                solver_min_cover_at_count_integrated_bounded(
                    ptr, empty_offsets.as_ptr(), 0, empty_ids.as_ptr(), null(), 0, 1,
                    0, null(), 0, 0,
                ),
                0
            );
        }
    }
}
