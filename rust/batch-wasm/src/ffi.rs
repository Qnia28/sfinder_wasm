use pc_core::{MAX_HEIGHT, Piece, tspin_kind_exact};
use std::cell::RefCell;

use crate::common::{BatchOperation, BatchWorkspace, MAX_OPERATIONS, locked_next_board, physics};
use crate::congruent::run_congruent;
use crate::cover_dag::run_engine;
use crate::queue_cache::MAX_QUEUE_LEN;

// Bit 63 marks a successful placement and must be above every board cell.
const _: () = assert!((MAX_HEIGHT as u32) * 10 < 63);

#[unsafe(no_mangle)]
pub extern "C" fn batch_place_exact(
    board: u64,
    piece: u32,
    target_cells: u64,
    height: u32,
    physics_id: u32,
) -> u64 {
    if !(2..=6).contains(&height) {
        return 0;
    }
    let Some(&piece) = Piece::ALL.get(piece as usize) else {
        return 0;
    };
    let Some(next) = locked_next_board(
        board,
        piece,
        target_cells,
        height as u8,
        physics(physics_id),
    ) else {
        return 0;
    };
    (1u64 << 63) | next
}

#[unsafe(no_mangle)]
pub extern "C" fn batch_tspin_kind(
    board: u64,
    target_cells: u64,
    height: u32,
    physics_id: u32,
) -> u32 {
    if !(2..=6).contains(&height) {
        return 0;
    }
    tspin_kind_exact(board, target_cells, height as u8, physics(physics_id)) as u32
}

thread_local! {
    static WORKSPACE: RefCell<BatchWorkspace> = RefCell::new(BatchWorkspace::default());
}

#[unsafe(no_mangle)]
pub extern "C" fn batch_engine_reset() {
    WORKSPACE.with(|cell| {
        let mut ws = cell.borrow_mut();
        ws.operations.clear();
        ws.queues.clear();
        ws.queue_generation = ws.queue_generation.wrapping_add(1).max(1);
        ws.variants.clear();
        ws.covered.clear();
        ws.congruent.clear();
        ws.bulk.clear();
        if !crate::common::in_session() {
            ws.prepared.clear();
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn batch_engine_add_operation(piece: u32, mask: u64) -> u32 {
    let Some(&piece) = Piece::ALL.get(piece as usize) else {
        return 0;
    };
    WORKSPACE.with(|cell| {
        let mut ws = cell.borrow_mut();
        if ws.operations.len() >= MAX_OPERATIONS {
            return 0;
        }
        ws.operations.push(BatchOperation { piece, mask });
        1
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn batch_engine_add_queue(queue: u64, len: u32) -> u32 {
    if len as usize > MAX_QUEUE_LEN || (0..len).any(|i| ((queue >> (i * 3)) & 7) >= 7) {
        return 0;
    }
    WORKSPACE.with(|cell| {
        let mut ws = cell.borrow_mut();
        ws.queue_generation = ws.queue_generation.wrapping_add(1).max(1);
        ws.queues.push((queue, len as u8));
        crate::diagnostics::add(13, 1);
        1
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn batch_engine_run(
    base: u64,
    height: u32,
    physics_id: u32,
    mode: u32,
    use_hold: u32,
) -> u32 {
    WORKSPACE.with(|cell| {
        let mut ws = cell.borrow_mut();
        if !run_engine(
            false,
            &mut ws,
            base,
            height,
            physics(physics_id),
            mode,
            use_hold != 0,
        ) {
            return u32::MAX;
        }
        ws.variants.len() as u32
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn batch_congruent_run(
    base: u64,
    fill: u64,
    height: u32,
    physics_id: u32,
    use_hold: u32,
    max_solutions: u32,
    packed_max_counts: u32,
) -> u32 {
    WORKSPACE.with(|cell| {
        let mut ws = cell.borrow_mut();
        if !run_congruent(
            &mut ws,
            base,
            fill,
            height,
            physics(physics_id),
            use_hold != 0,
            max_solutions as usize,
            packed_max_counts,
        ) {
            return u32::MAX;
        }
        ws.congruent.len() as u32
    })
}

// This API intentionally returns coverage only; all-variant callers retain the
// unfiltered geometry DAG and its complete trace contract.
#[unsafe(no_mangle)]
pub extern "C" fn batch_engine_run_coverage(
    base: u64,
    height: u32,
    physics_id: u32,
    mode: u32,
    use_hold: u32,
) -> u32 {
    WORKSPACE.with(|cell| {
        let mut ws = cell.borrow_mut();
        if !run_engine(
            true,
            &mut ws,
            base,
            height,
            physics(physics_id),
            mode,
            use_hold != 0,
        ) {
            return u32::MAX;
        }
        ws.covered.iter().map(|&x| x as u32).sum()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn batch_session_begin() {
    crate::common::begin_session();
}
#[unsafe(no_mangle)]
pub extern "C" fn batch_session_end() {
    crate::common::end_session();
    if !crate::common::in_session() {
        WORKSPACE.with(|cell| {
            let mut ws = cell.borrow_mut();
            ws.prepared.clear();
            ws.queue_generation = ws.queue_generation.wrapping_add(1).max(1);
        });
    }
}
// Owned JS copies are made before any subsequent call can grow WASM memory.
// Each variant occupies six u32 words: IDs lo/hi, clears lo/hi, spins, PC mask.
#[unsafe(no_mangle)]
pub extern "C" fn batch_engine_variants_ptr() -> *const u32 {
    WORKSPACE.with(|cell| {
        let mut ws = cell.borrow_mut();
        let mut bulk = std::mem::take(&mut ws.bulk);
        bulk.clear();
        for v in &ws.variants {
            bulk.extend_from_slice(&[
                v.ids as u32,
                (v.ids >> 32) as u32,
                v.clears as u32,
                (v.clears >> 32) as u32,
                v.tspins,
                v.pc_mask as u32,
            ]);
        }
        crate::diagnostics::add(14, bulk.len() as u64);
        ws.bulk = bulk;
        ws.bulk.as_ptr()
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn batch_engine_covered_ptr() -> *const u8 {
    WORKSPACE.with(|cell| cell.borrow().covered.as_ptr())
}

#[cfg(feature = "research")]
#[unsafe(no_mangle)]
pub extern "C" fn batch_engine_set_frontier_budget(nodes: u32) {
    WORKSPACE.with(|cell| {
        cell.borrow_mut().research.frontier_budget = Some((nodes as usize).min(200_000))
    });
}
#[cfg(feature = "research")]
#[unsafe(no_mangle)]
pub extern "C" fn batch_engine_frontier_fallback() -> u32 {
    WORKSPACE.with(|cell| cell.borrow().research.frontier_fallback as u32)
}

#[cfg(feature = "research")]
#[unsafe(no_mangle)]
pub extern "C" fn batch_congruent_max_height() -> u32 {
    6
}

// Handles are valid only inside the owning synchronous session. Any queue
// mutation/reset or outer session exit advances the generation.
#[unsafe(no_mangle)]
pub extern "C" fn batch_engine_queue_handle() -> u64 {
    if !crate::common::in_session() {
        return 0;
    }
    WORKSPACE.with(|cell| cell.borrow().queue_generation)
}

#[unsafe(no_mangle)]
pub extern "C" fn batch_engine_reset_with_queues(handle: u64) -> u32 {
    if handle == 0 || !crate::common::in_session() {
        return 0;
    }
    WORKSPACE.with(|cell| {
        let mut ws = cell.borrow_mut();
        if ws.queue_generation != handle {
            return 0;
        }
        ws.operations.clear();
        ws.variants.clear();
        ws.covered.clear();
        ws.congruent.clear();
        ws.bulk.clear();
        1
    })
}

// Each solution is [operation count, order count], then operations (piece,
// mask lo/hi) and orders (lo/hi). Consumers copy before another engine call.
#[unsafe(no_mangle)]
pub extern "C" fn batch_congruent_words_ptr() -> *const u32 {
    WORKSPACE.with(|cell| {
        let mut ws = cell.borrow_mut();
        let mut bulk = std::mem::take(&mut ws.bulk);
        bulk.clear();
        for solution in &ws.congruent {
            bulk.extend_from_slice(&[
                solution.operations.len() as u32,
                solution.orders.len() as u32,
            ]);
            for op in &solution.operations {
                bulk.extend_from_slice(&[op.piece as u32, op.mask as u32, (op.mask >> 32) as u32]);
            }
            for &order in &solution.orders {
                bulk.extend_from_slice(&[order as u32, (order >> 32) as u32]);
            }
        }
        crate::diagnostics::add(14, bulk.len() as u64);
        ws.bulk = bulk;
        ws.bulk.as_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn batch_engine_bulk_word_count() -> u32 {
    WORKSPACE.with(|cell| cell.borrow().bulk.len() as u32)
}

#[unsafe(no_mangle)]
pub extern "C" fn batch_engine_covered_count() -> u32 {
    WORKSPACE.with(|cell| cell.borrow().covered.iter().filter(|&&x| x != 0).count() as u32)
}

#[unsafe(no_mangle)]
pub extern "C" fn batch_engine_covered_indices_ptr() -> *const u32 {
    WORKSPACE.with(|cell| {
        let mut ws = cell.borrow_mut();
        let mut bulk = std::mem::take(&mut ws.bulk);
        bulk.clear();
        for (index, &covered) in ws.covered.iter().enumerate() {
            if covered != 0 {
                bulk.push(index as u32);
            }
        }
        crate::diagnostics::add(14, bulk.len() as u64);
        ws.bulk = bulk;
        ws.bulk.as_ptr()
    })
}

#[cfg(feature = "research")]
#[unsafe(no_mangle)]
pub extern "C" fn batch_congruent_set_engines(tiling: u32, orders: u32, budget: u32) -> u32 {
    if tiling > 2 || orders > 4 || budget > 200_000 {
        return 0;
    }
    WORKSPACE.with(|cell| {
        let research = &mut cell.borrow_mut().research;
        research.tiling_engine = tiling as u8;
        research.order_engine = orders as u8;
        research.order_budget = Some(budget as usize);
    });
    1
}
#[cfg(feature = "research")]
#[unsafe(no_mangle)]
pub extern "C" fn batch_congruent_order_fallback() -> u32 {
    WORKSPACE.with(|cell| cell.borrow().research.order_fallback as u32)
}
