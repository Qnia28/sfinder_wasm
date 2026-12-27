use crate::{raw_input_slice, state::WasmSolver};
use pc_core::cover::{
    BoundedCoverResult, CoverResult, cover_kernel_csr, refine_cover_quality_csr,
    solve_cover_optimal, solve_cover_size_best_effort, solve_cover_size_bounded,
    solve_quality_integrated_bounded, solve_quality_integrated_dominance_bounded,
    solve_quality_threshold_bounded, solve_quality_threshold_bounded_with_options,
    solve_quality_threshold_with_locked_prefix,
};
#[cfg(feature = "research")]
use pc_core::cover::{
    solve_quality_integrated_partitioned_bounded, solve_quality_threshold_progress_bounded,
};

const COVER_ERROR: u32 = u32::MAX;
const COVER_BUDGET_EXCEEDED: u32 = u32::MAX - 1;

pub const COVER_FLAG_INTEGRATED: u32 = 1 << 0;
pub const COVER_FLAG_DOMINANCE: u32 = 1 << 1;
pub const COVER_FLAG_ANY_TIE: u32 = 1 << 2;
#[cfg(feature = "research")]
pub const COVER_FLAG_RECORD_PROVEN_PREFIX: u32 = 1 << 3;
#[cfg(feature = "research")]
pub const COVER_FLAG_PARTITIONED: u32 = 1 << 4;

const COVER_FLAGS_INTEGRATED_DOMINANCE: u32 = COVER_FLAG_INTEGRATED | COVER_FLAG_DOMINANCE;
#[cfg(feature = "research")]
const COVER_FLAGS_INTEGRATED_PARTITIONED: u32 = COVER_FLAG_INTEGRATED | COVER_FLAG_PARTITIONED;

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
    let (offsets, ids) = unsafe {
        raw_cover_csr(
            offsets_ptr,
            case_count,
            ids_ptr,
            entry_count,
            solution_count,
        )?
    };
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

fn reset_cover_outputs(solver: &mut WasmSolver) {
    solver.cover_selected.clear();
    solver.cover_quality.clear();
    solver.cover_searched_states = 0;
    solver.cover_lower_bound = 0;
}

fn store_cover_result(solver: &mut WasmSolver, result: CoverResult) -> u32 {
    solver.cover_selected = result.selected;
    solver.cover_quality = result.quality;
    solver.cover_searched_states = result.searched_states;
    solver.cover_selected.len() as u32
}

fn store_bounded_result(solver: &mut WasmSolver, outcome: BoundedCoverResult) -> u32 {
    let (completed, result) = match outcome {
        BoundedCoverResult::Proven(result) => (true, result),
        BoundedCoverResult::BudgetExceeded(result) => (false, result),
    };
    let len = store_cover_result(solver, result);
    if completed {
        len
    } else {
        COVER_BUDGET_EXCEEDED
    }
}

type DecodedCoverInput<'a> = (&'a mut WasmSolver, Vec<Vec<(u32, u32)>>, &'a [u32]);

#[allow(clippy::too_many_arguments)]
unsafe fn prepare_seeded_cover_call<'a>(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    quality_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
    cover_size: u32,
    seed_ptr: *const u32,
    seed_count: u32,
) -> Option<DecodedCoverInput<'a>> {
    if ptr.is_null() || seed_count != cover_size {
        return None;
    }
    let seed = unsafe { raw_input_slice(seed_ptr, seed_count as usize)? };
    if seed.iter().any(|&id| id >= solution_count) {
        return None;
    }
    let cases = unsafe {
        raw_cover_cases(
            offsets_ptr,
            case_count,
            ids_ptr,
            quality_ptr,
            entry_count,
            solution_count,
        )?
    };
    let solver = unsafe { &mut *ptr };
    reset_cover_outputs(solver);
    Some((solver, cases, seed))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_kernelize(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
) -> u32 {
    if ptr.is_null() {
        return COVER_ERROR;
    }
    let Some((offsets, ids)) = (unsafe {
        raw_cover_csr(
            offsets_ptr,
            case_count,
            ids_ptr,
            entry_count,
            solution_count,
        )
    }) else {
        return COVER_ERROR;
    };
    let Some(kernel) = cover_kernel_csr(offsets, ids, solution_count as usize) else {
        return COVER_ERROR;
    };
    let solver = unsafe { &mut *ptr };
    solver.cover_kernel_offsets.clear();
    solver.cover_kernel_ids.clear();
    solver.cover_kernel_solution_ids = kernel.solution_ids;
    solver.cover_kernel_forced = kernel.forced;
    solver.cover_kernel_offsets.reserve(kernel.cases.len() + 1);
    solver.cover_kernel_offsets.push(0);
    for row in kernel.cases {
        solver.cover_kernel_ids.extend(row);
        solver
            .cover_kernel_offsets
            .push(solver.cover_kernel_ids.len() as u32);
    }
    solver.cover_kernel_offsets.len().saturating_sub(1) as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_kernel_case_count(ptr: *const WasmSolver) -> u32 {
    if ptr.is_null() {
        0
    } else {
        unsafe { (&*ptr).cover_kernel_offsets.len().saturating_sub(1) as u32 }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_kernel_entry_count(ptr: *const WasmSolver) -> u32 {
    if ptr.is_null() {
        0
    } else {
        unsafe { (&*ptr).cover_kernel_ids.len() as u32 }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_kernel_solution_count(ptr: *const WasmSolver) -> u32 {
    if ptr.is_null() {
        0
    } else {
        unsafe { (&*ptr).cover_kernel_solution_ids.len() as u32 }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_kernel_forced_count(ptr: *const WasmSolver) -> u32 {
    if ptr.is_null() {
        0
    } else {
        unsafe { (&*ptr).cover_kernel_forced.len() as u32 }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_kernel_offsets_ptr(ptr: *const WasmSolver) -> *const u32 {
    if ptr.is_null() {
        core::ptr::null()
    } else {
        unsafe { (&*ptr).cover_kernel_offsets.as_ptr() }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_kernel_ids_ptr(ptr: *const WasmSolver) -> *const u32 {
    if ptr.is_null() {
        core::ptr::null()
    } else {
        unsafe { (&*ptr).cover_kernel_ids.as_ptr() }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_kernel_solution_ids_ptr(
    ptr: *const WasmSolver,
) -> *const u32 {
    if ptr.is_null() {
        core::ptr::null()
    } else {
        unsafe { (&*ptr).cover_kernel_solution_ids.as_ptr() }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_kernel_forced_ptr(ptr: *const WasmSolver) -> *const u32 {
    if ptr.is_null() {
        core::ptr::null()
    } else {
        unsafe { (&*ptr).cover_kernel_forced.as_ptr() }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_size(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
) -> u32 {
    unsafe {
        solver_cover_size_bounded(
            ptr,
            offsets_ptr,
            case_count,
            ids_ptr,
            entry_count,
            solution_count,
            0,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_size_bounded(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
    node_limit: u32,
) -> u32 {
    unsafe {
        solve_size(
            ptr,
            offsets_ptr,
            case_count,
            ids_ptr,
            entry_count,
            solution_count,
            node_limit,
            false,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_size_best_effort(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
    node_limit: u32,
) -> u32 {
    unsafe {
        solve_size(
            ptr,
            offsets_ptr,
            case_count,
            ids_ptr,
            entry_count,
            solution_count,
            node_limit,
            true,
        )
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn solve_size(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
    node_limit: u32,
    best_effort: bool,
) -> u32 {
    if ptr.is_null() {
        return COVER_ERROR;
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
        return COVER_ERROR;
    };
    let solver = unsafe { &mut *ptr };
    reset_cover_outputs(solver);
    // Zero disables both the node cap and the estimated-work handoff.
    let budget = (node_limit != 0).then_some(u64::from(node_limit));
    if best_effort {
        let Some((result, lower_bound)) =
            solve_cover_size_best_effort(&cases, solution_count as usize, budget)
        else {
            return COVER_ERROR;
        };
        solver.cover_lower_bound = lower_bound as u32;
        return store_cover_result(solver, result);
    }
    let Some(result) = solve_cover_size_bounded(&cases, solution_count as usize, budget) else {
        return COVER_ERROR;
    };
    store_bounded_result(solver, result)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_lower_bound(ptr: *const WasmSolver) -> u32 {
    if ptr.is_null() {
        0
    } else {
        unsafe { &*ptr }.cover_lower_bound
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_optimal(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    quality_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
) -> u32 {
    if ptr.is_null() {
        return COVER_ERROR;
    }
    let Some(cases) = (unsafe {
        raw_cover_cases(
            offsets_ptr,
            case_count,
            ids_ptr,
            quality_ptr,
            entry_count,
            solution_count,
        )
    }) else {
        return COVER_ERROR;
    };
    let solver = unsafe { &mut *ptr };
    reset_cover_outputs(solver);
    let Some(result) = solve_cover_optimal(&cases, solution_count as usize) else {
        return COVER_ERROR;
    };
    store_cover_result(solver, result)
}

enum FixedCountSearch {
    LockedPrefix,
    Threshold,
    ThresholdAnyTie,
    Integrated,
    Dominance,
    #[cfg(feature = "research")]
    Progress,
    #[cfg(feature = "research")]
    Partitioned,
}

#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_quality_at_size(
    ptr: *mut WasmSolver,
    offsets_ptr: *const u32,
    case_count: u32,
    ids_ptr: *const u32,
    quality_ptr: *const u32,
    entry_count: u32,
    solution_count: u32,
    cover_size: u32,
    seed_ptr: *const u32,
    seed_count: u32,
    locked_ptr: *const u32,
    locked_count: u32,
    state_budget: u32,
    flags: u32,
) -> u32 {
    let search = match (flags, locked_count, state_budget) {
        (0, 0, _) => FixedCountSearch::Threshold,
        (0, _, 0) => FixedCountSearch::LockedPrefix,
        (COVER_FLAG_ANY_TIE, 0, _) => FixedCountSearch::ThresholdAnyTie,
        (COVER_FLAG_INTEGRATED, 0, _) => FixedCountSearch::Integrated,
        (COVER_FLAGS_INTEGRATED_DOMINANCE, 0, _) => FixedCountSearch::Dominance,
        #[cfg(feature = "research")]
        (COVER_FLAG_RECORD_PROVEN_PREFIX, 0, _) => FixedCountSearch::Progress,
        #[cfg(feature = "research")]
        (COVER_FLAGS_INTEGRATED_PARTITIONED, 0, _) => FixedCountSearch::Partitioned,
        _ => return COVER_ERROR,
    };
    let Some(locked) = (unsafe { raw_input_slice(locked_ptr, locked_count as usize) }) else {
        return COVER_ERROR;
    };
    #[cfg(feature = "research")]
    if matches!(
        search,
        FixedCountSearch::Threshold
            | FixedCountSearch::ThresholdAnyTie
            | FixedCountSearch::Progress
    ) && !ptr.is_null()
    {
        unsafe { &mut *ptr }.cover_proven_prefix.clear();
    }
    let Some((solver, cases, seed)) = (unsafe {
        prepare_seeded_cover_call(
            ptr,
            offsets_ptr,
            case_count,
            ids_ptr,
            quality_ptr,
            entry_count,
            solution_count,
            cover_size,
            seed_ptr,
            seed_count,
        )
    }) else {
        return COVER_ERROR;
    };
    let solution_count = solution_count as usize;
    let cover_size = cover_size as usize;
    let budget = (state_budget != 0).then_some(u64::from(state_budget));
    let outcome = match search {
        FixedCountSearch::LockedPrefix => solve_quality_threshold_with_locked_prefix(
            &cases,
            solution_count,
            cover_size,
            seed,
            locked,
        )
        .map(BoundedCoverResult::Proven),
        FixedCountSearch::Threshold => {
            solve_quality_threshold_bounded(&cases, solution_count, cover_size, seed, budget)
        }
        FixedCountSearch::ThresholdAnyTie => solve_quality_threshold_bounded_with_options(
            &cases,
            solution_count,
            cover_size,
            seed,
            budget,
            true,
        ),
        FixedCountSearch::Integrated => {
            solve_quality_integrated_bounded(&cases, solution_count, cover_size, seed, budget)
        }
        FixedCountSearch::Dominance => solve_quality_integrated_dominance_bounded(
            &cases,
            solution_count,
            cover_size,
            seed,
            budget,
        ),
        #[cfg(feature = "research")]
        FixedCountSearch::Partitioned => solve_quality_integrated_partitioned_bounded(
            &cases,
            solution_count,
            cover_size,
            seed,
            budget,
        ),
        #[cfg(feature = "research")]
        FixedCountSearch::Progress => solve_quality_threshold_progress_bounded(
            &cases,
            solution_count,
            cover_size,
            seed,
            budget,
        )
        .map(|(result, prefix)| {
            solver.cover_proven_prefix = prefix;
            result
        }),
    };
    let Some(result) = outcome else {
        return COVER_ERROR;
    };
    store_bounded_result(solver, result)
}

#[cfg(feature = "research")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_proven_prefix_len(ptr: *const WasmSolver) -> u32 {
    if ptr.is_null() {
        0
    } else {
        unsafe { &*ptr }.cover_proven_prefix.len() as u32
    }
}

#[cfg(feature = "research")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_proven_prefix(ptr: *const WasmSolver, index: u32) -> u32 {
    if ptr.is_null() {
        return u32::MAX;
    }
    unsafe { &*ptr }
        .cover_proven_prefix
        .get(index as usize)
        .copied()
        .unwrap_or(u32::MAX)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_selected(ptr: *mut WasmSolver, index: u32) -> u32 {
    if ptr.is_null() {
        return u32::MAX;
    }
    unsafe { &*ptr }
        .cover_selected
        .get(index as usize)
        .copied()
        .unwrap_or(u32::MAX)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_quality_len(ptr: *mut WasmSolver) -> u32 {
    if ptr.is_null() {
        0
    } else {
        unsafe { &*ptr }.cover_quality.len() as u32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_quality(ptr: *mut WasmSolver, index: u32) -> u32 {
    if ptr.is_null() {
        return 0;
    }
    unsafe { &*ptr }
        .cover_quality
        .get(index as usize)
        .copied()
        .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_searched_states(ptr: *mut WasmSolver) -> u64 {
    if ptr.is_null() {
        0
    } else {
        unsafe { &*ptr }.cover_searched_states
    }
}

#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_cover_refine_2x2(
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
        return COVER_ERROR;
    }
    let Some((offsets, ids)) = (unsafe {
        raw_cover_csr(
            offsets_ptr,
            case_count,
            ids_ptr,
            entry_count,
            solution_count,
        )
    }) else {
        return COVER_ERROR;
    };
    let Some(qualities) = (unsafe { raw_input_slice(quality_ptr, entry_count as usize) }) else {
        return COVER_ERROR;
    };
    let Some(seed) = (unsafe { raw_input_slice(seed_ptr, seed_count as usize) }) else {
        return COVER_ERROR;
    };
    let solver = unsafe { &mut *ptr };
    solver.cover_selected.clear();
    solver.cover_quality.clear();
    let Some((selected, quality, passes)) = refine_cover_quality_csr(
        offsets,
        ids,
        qualities,
        solution_count as usize,
        seed,
        max_passes as usize,
    ) else {
        return COVER_ERROR;
    };
    solver.cover_selected = selected;
    solver.cover_quality = quality;
    passes
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ptr::null;

    // {0,1} covers every case at quality 1; {2,3} covers every case at quality 5.
    const OFFSETS: [u32; 4] = [0, 2, 4, 8];
    const IDS: [u32; 8] = [0, 2, 1, 3, 0, 1, 2, 3];
    const QUALITIES: [u32; 8] = [1, 5, 1, 5, 1, 1, 5, 5];
    const SEED: [u32; 2] = [0, 1];
    const OPTIMAL: [u32; 2] = [2, 3];

    unsafe fn call_at_count(
        ptr: *mut WasmSolver,
        seed: &[u32],
        locked: &[u32],
        budget: u32,
        flags: u32,
    ) -> u32 {
        unsafe {
            solver_cover_quality_at_size(
                ptr,
                OFFSETS.as_ptr(),
                3,
                IDS.as_ptr(),
                QUALITIES.as_ptr(),
                8,
                4,
                2,
                seed.as_ptr(),
                seed.len() as u32,
                locked.as_ptr(),
                locked.len() as u32,
                budget,
                flags,
            )
        }
    }

    #[test]
    fn empty_cover_accepts_an_empty_seed_and_replaces_previous_results() {
        let mut solver = WasmSolver::new(2);
        let ptr = &raw mut solver;
        let offsets = [0, 1];
        let ids = [0];
        let qualities = [3];
        let empty_offsets = [0];

        unsafe {
            let call_empty = |flags| {
                solver_cover_quality_at_size(
                    ptr,
                    empty_offsets.as_ptr(),
                    0,
                    null(),
                    null(),
                    0,
                    1,
                    0,
                    null(),
                    0,
                    null(),
                    0,
                    0,
                    flags,
                )
            };
            assert_eq!(
                solver_cover_optimal(
                    ptr,
                    offsets.as_ptr(),
                    1,
                    ids.as_ptr(),
                    qualities.as_ptr(),
                    1,
                    1
                ),
                1
            );
            assert_eq!(solver_cover_selected(ptr, 0), 0);
            assert_eq!(solver_cover_quality_len(ptr), 1);
            assert_eq!(call_empty(0), 0);
            assert_eq!(solver_cover_selected(ptr, 0), u32::MAX);
            assert_eq!(solver_cover_quality_len(ptr), 0);
            assert_eq!(solver_cover_searched_states(ptr), 0);

            #[cfg(feature = "research")]
            {
                assert_eq!(call_empty(COVER_FLAG_RECORD_PROVEN_PREFIX), 0);
                assert_eq!(solver_cover_proven_prefix_len(ptr), 0);
            }
            assert_eq!(call_empty(COVER_FLAG_INTEGRATED), 0);
            assert_eq!(call_empty(COVER_FLAG_ANY_TIE), 0);
        }
    }

    fn read_selected(ptr: *mut WasmSolver, len: u32) -> Vec<u32> {
        (0..len)
            .map(|i| unsafe { solver_cover_selected(ptr, i) })
            .collect()
    }

    fn read_quality(ptr: *mut WasmSolver) -> Vec<u32> {
        let len = unsafe { solver_cover_quality_len(ptr) };
        (0..len)
            .map(|i| unsafe { solver_cover_quality(ptr, i) })
            .collect()
    }

    #[test]
    fn fixed_count_accepts_only_supported_masks_and_lock_combinations() {
        let mut solver = WasmSolver::new(2);
        let ptr = &raw mut solver;

        unsafe {
            for flags in 0..32 {
                let expected = match flags {
                    0x00 | 0x01 | 0x03 | 0x04 => 2,
                    #[cfg(feature = "research")]
                    0x08 | 0x11 => 2,
                    _ => COVER_ERROR,
                };
                for budget in [0, 1_000_000] {
                    assert_eq!(
                        call_at_count(ptr, &SEED, &[], budget, flags),
                        expected,
                        "flags={flags:#x}, budget={budget}"
                    );
                    if expected == 2 {
                        assert_eq!(read_selected(ptr, 2), OPTIMAL);
                        assert_eq!(read_quality(ptr), [5, 5, 5]);
                    }
                }
                let expected_locked = if flags == 0 { 2 } else { COVER_ERROR };
                assert_eq!(
                    call_at_count(ptr, &OPTIMAL, &[3], 0, flags),
                    expected_locked,
                    "locked prefix, flags={flags:#x}"
                );
                assert_eq!(
                    call_at_count(ptr, &OPTIMAL, &[3], 1, flags),
                    COVER_ERROR,
                    "locked prefix and nonzero budget, flags={flags:#x}"
                );
            }
            for bit in 5..u32::BITS {
                assert_eq!(
                    call_at_count(ptr, &SEED, &[], 0, COVER_FLAG_INTEGRATED | (1 << bit)),
                    COVER_ERROR,
                    "unknown flag bit {bit}"
                );
            }
            assert_eq!(call_at_count(ptr, &OPTIMAL, &[2], 0, 0), COVER_ERROR);
        }
    }

    #[test]
    fn any_tie_handles_unlimited_and_exhausted_budgets() {
        let mut solver = WasmSolver::new(2);
        let ptr = &raw mut solver;

        unsafe {
            let call = |budget, flags| call_at_count(ptr, &SEED, &[], budget, flags);
            assert_eq!(call(0, 0), 2);
            let stable_quality = read_quality(ptr);

            assert_eq!(call(0, COVER_FLAG_ANY_TIE), 2);
            assert_eq!(read_selected(ptr, 2), OPTIMAL);
            assert_eq!(read_quality(ptr), stable_quality);
            assert!(solver_cover_searched_states(ptr) > 0);

            assert_eq!(call(1_000_000, COVER_FLAG_ANY_TIE), 2);
            assert_eq!(read_selected(ptr, 2), OPTIMAL);
            assert_eq!(read_quality(ptr), stable_quality);

            assert_eq!(call(1, COVER_FLAG_ANY_TIE), COVER_BUDGET_EXCEEDED);
            assert_eq!(solver_cover_searched_states(ptr), 1);
            let incumbent = read_selected(ptr, 2);
            assert!(incumbent.iter().all(|&id| id < 4));
            assert!(OFFSETS.windows(2).all(|row| {
                IDS[row[0] as usize..row[1] as usize]
                    .iter()
                    .any(|id| incumbent.contains(id))
            }));
        }
    }

    #[cfg(feature = "research")]
    #[test]
    fn progress_reports_proven_prefix_and_threshold_modes_clear_it() {
        let mut solver = WasmSolver::new(2);
        let ptr = &raw mut solver;

        unsafe {
            for (next_flags, budget, expected) in [
                (0, 0, 2),
                (COVER_FLAG_ANY_TIE, 0, 2),
                (COVER_FLAG_RECORD_PROVEN_PREFIX, 1, COVER_BUDGET_EXCEEDED),
            ] {
                assert_eq!(
                    call_at_count(ptr, &SEED, &[], 0, COVER_FLAG_RECORD_PROVEN_PREFIX),
                    2
                );
                assert_eq!(solver_cover_proven_prefix_len(ptr), 1);
                assert_eq!(solver_cover_proven_prefix(ptr, 0), 3);
                assert_eq!(solver_cover_proven_prefix(ptr, 1), u32::MAX);

                assert_eq!(call_at_count(ptr, &SEED, &[], budget, next_flags), expected);
                assert_eq!(solver_cover_proven_prefix_len(ptr), 0);
            }
        }
    }
}
