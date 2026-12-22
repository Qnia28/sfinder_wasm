use crate::state::WasmSolver;

#[unsafe(no_mangle)]
pub extern "C" fn solver_new(height: u32) -> *mut WasmSolver {
    if !(2..=6).contains(&height) {
        return core::ptr::null_mut();
    }
    Box::into_raw(Box::new(WasmSolver::new(height as u8)))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_free(ptr: *mut WasmSolver) {
    if !ptr.is_null() {
        drop(unsafe { Box::from_raw(ptr) })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_release_scratch(ptr: *mut WasmSolver) {
    if ptr.is_null() {
        return;
    }
    let solver = unsafe { &mut *ptr };
    solver.solutions = Vec::new();
    solver.solution_saves = Vec::new();
    solver.pattern_offsets = Vec::new();
    solver.pattern_case_ids = Vec::new();
    solver.pattern_order_counts = Vec::new();
    solver.path_coverage_counts = Vec::new();
    solver.save_outcome_words = Vec::new();
    solver.cover_selected = Vec::new();
    solver.cover_quality = Vec::new();
    #[cfg(feature = "research")]
    {
        solver.cover_proven_prefix = Vec::new();
    }
    solver.cover_kernel_offsets = Vec::new();
    solver.cover_kernel_ids = Vec::new();
    solver.cover_kernel_solution_ids = Vec::new();
    solver.cover_kernel_forced = Vec::new();
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_alloc(len: usize) -> *mut u8 {
    let mut b = vec![0u8; len].into_boxed_slice();
    let p = b.as_mut_ptr();
    core::mem::forget(b);
    p
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wasm_dealloc(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        let s = core::ptr::slice_from_raw_parts_mut(ptr, len);
        drop(unsafe { Box::from_raw(s) })
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_alloc_u32(len: usize) -> *mut u32 {
    let mut b = vec![0u32; len].into_boxed_slice();
    let p = b.as_mut_ptr();
    core::mem::forget(b);
    p
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wasm_dealloc_u32(ptr: *mut u32, len: usize) {
    if !ptr.is_null() {
        let s = core::ptr::slice_from_raw_parts_mut(ptr, len);
        drop(unsafe { Box::from_raw(s) })
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn wasm_alloc_u64(len: usize) -> *mut u64 {
    let mut b = vec![0u64; len].into_boxed_slice();
    let p = b.as_mut_ptr();
    core::mem::forget(b);
    p
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wasm_dealloc_u64(ptr: *mut u64, len: usize) {
    if !ptr.is_null() {
        let s = core::ptr::slice_from_raw_parts_mut(ptr, len);
        drop(unsafe { Box::from_raw(s) })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_load_legal_pack(
    ptr: *mut WasmSolver,
    data: *const u8,
    len: usize,
) -> u32 {
    if ptr.is_null() || data.is_null() {
        return 0;
    }
    let bytes = unsafe { core::slice::from_raw_parts(data, len) };
    unsafe { &mut *ptr }.core.load_legal_pack(bytes) as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn solver_share_legal(dst: *mut WasmSolver, src: *const WasmSolver) -> u32 {
    // Equal pointers would alias the `&mut` destination with the source.
    if dst.is_null() || src.is_null() || core::ptr::eq(dst, src) {
        return 0;
    }
    unsafe { (*dst).core.share_legal_from(&(*src).core) as u32 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{enumeration::solver_can_pc_pattern_many, stats::solver_probability_session};
    use pc_core::Piece;

    #[test]
    fn release_scratch_frees_every_result_buffer() {
        let mut solver = WasmSolver::new(2);
        solver.solutions.reserve(1);
        solver.solution_saves.reserve(1);
        solver.pattern_offsets.reserve(1);
        solver.pattern_case_ids.reserve(1);
        solver.pattern_order_counts.reserve(1);
        solver.path_coverage_counts.reserve(1);
        solver.save_outcome_words.reserve(1);
        solver.cover_selected.reserve(1);
        solver.cover_quality.reserve(1);
        #[cfg(feature = "research")]
        solver.cover_proven_prefix.reserve(1);
        solver.cover_kernel_offsets.reserve(1);
        solver.cover_kernel_ids.reserve(1);
        solver.cover_kernel_solution_ids.reserve(1);
        solver.cover_kernel_forced.reserve(1);
        solver.cover_searched_states = 17;

        unsafe {
            solver_release_scratch(core::ptr::null_mut());
            solver_release_scratch(&raw mut solver);
        }

        assert_eq!(solver.solutions.capacity(), 0);
        assert_eq!(solver.solution_saves.capacity(), 0);
        assert_eq!(solver.pattern_offsets.capacity(), 0);
        assert_eq!(solver.pattern_case_ids.capacity(), 0);
        assert_eq!(solver.pattern_order_counts.capacity(), 0);
        assert_eq!(solver.path_coverage_counts.capacity(), 0);
        assert_eq!(solver.save_outcome_words.capacity(), 0);
        assert_eq!(solver.cover_selected.capacity(), 0);
        assert_eq!(solver.cover_quality.capacity(), 0);
        #[cfg(feature = "research")]
        assert_eq!(solver.cover_proven_prefix.capacity(), 0);
        assert_eq!(solver.cover_kernel_offsets.capacity(), 0);
        assert_eq!(solver.cover_kernel_ids.capacity(), 0);
        assert_eq!(solver.cover_kernel_solution_ids.capacity(), 0);
        assert_eq!(solver.cover_kernel_forced.capacity(), 0);
        assert_eq!(solver.cover_searched_states, 17);
    }

    #[test]
    fn release_scratch_preserves_legal_tables_placement_cache_and_probability_dags() {
        let mut solver = WasmSolver::new(2);
        let ptr = &raw mut solver;
        // A single stage-0 board (empty).
        let legal_pack = b"LGB1\x01\x00\x01\x00\x00\x00\x00";
        let len = 5;
        let queue = (0..len).fold(0u64, |bits, _| (bits << 3) | Piece::O as u64);
        let stats = |s: &WasmSolver| {
            [
                s.core.nodes,
                s.core.memo_hits,
                s.core.placement_cache_hits,
                s.core.placement_cache_misses,
                s.core.placement_cache_evictions,
                s.core.legal_rejects,
                s.core.probability_paths,
                s.core.probability_dag_hits,
            ]
        };

        unsafe {
            assert_eq!(
                solver_load_legal_pack(ptr, legal_pack.as_ptr(), legal_pack.len()),
                1
            );
            assert_eq!(solver_probability_session(ptr, 1), 1);
            let run_pattern = || {
                let mut covered = 0;
                assert_eq!(
                    solver_can_pc_pattern_many(ptr, 0, &queue, &len, 1, 0, &mut covered),
                    1
                );
                assert_eq!(covered, 1);
            };
            run_pattern();
            run_pattern();

            let placement_entries = solver.core.placement_cache_entries();
            let placement_bytes = solver.core.placement_cache_estimated_bytes();
            let dag_bytes = solver.core.probability_dag_bytes;
            let legal_bytes = solver.core.legal_memory_bytes();
            let saved_stats = stats(&solver);
            assert!(placement_entries > 0);
            assert!(dag_bytes > 0);
            assert!(legal_bytes > 0);
            assert!(solver.core.nodes > 0);
            assert_eq!(solver.core.probability_dag_hits, 1);

            solver_release_scratch(ptr);

            assert_eq!(solver.core.legal_pack_version(), 1);
            assert_eq!(solver.core.legal_count(0), 1);
            assert_eq!(solver.core.legal_memory_bytes(), legal_bytes);
            assert_eq!(solver.core.placement_cache_entries(), placement_entries);
            assert_eq!(
                solver.core.placement_cache_estimated_bytes(),
                placement_bytes
            );
            assert_eq!(solver.core.probability_session_depth, 1);
            assert_eq!(solver.core.probability_dag_bytes, dag_bytes);
            assert_eq!(stats(&solver), saved_stats);

            run_pattern();
            assert_eq!(solver.core.probability_dag_hits, 2);
        }
    }
}
