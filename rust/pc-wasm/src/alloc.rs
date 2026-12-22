use std::alloc::Layout;

const PAGE_BYTES: usize = 64 * 1024;

fn reserve_layout(after: usize) -> Option<Layout> {
    let pages = (after / 4).clamp(256, 512);
    // Leave 16 MiB below the wasm32 address limit, without computing 4 GiB in bytes.
    if after + pages > 65_536 - 256 {
        return None;
    }
    Layout::from_size_align(pages * PAGE_BYTES, 16).ok()
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use super::reserve_layout;
    use core::arch::wasm32::memory_size;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    struct ReserveAllocator;

    #[global_allocator]
    static ALLOCATOR: ReserveAllocator = ReserveAllocator;

    thread_local! {
        static RESERVING: Cell<bool> = const { Cell::new(false) };
    }

    fn with_reserve(allocate: impl FnOnce() -> *mut u8) -> *mut u8 {
        let before = memory_size(0);
        let ptr = allocate();
        let after = memory_size(0);
        if after > before && !ptr.is_null() {
            reserve(after);
        }
        ptr
    }

    #[cold]
    fn reserve(after: usize) {
        let Some(layout) = reserve_layout(after) else {
            return;
        };
        if RESERVING.replace(true) {
            return;
        }
        // Freeing through System leaves the extra space available to dlmalloc.
        unsafe {
            let spare = System.alloc(layout);
            if !spare.is_null() {
                System.dealloc(spare, layout);
            }
        }
        RESERVING.set(false);
    }

    unsafe impl GlobalAlloc for ReserveAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            with_reserve(|| unsafe { System.alloc(layout) })
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            with_reserve(|| unsafe { System.alloc_zeroed(layout) })
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            with_reserve(|| unsafe { System.realloc(ptr, layout, new_size) })
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            unsafe { System.dealloc(ptr, layout) }
        }
    }
}

#[test]
fn reserve_leaves_headroom_at_the_wasm32_limit() {
    for (after, mib) in [(18, 16), (1536, 24), (64_768, 32)] {
        let layout = reserve_layout(after).unwrap();
        assert_eq!(layout.size(), mib * 1024 * 1024);
        assert_eq!(layout.align(), 16);
    }
    for after in [64_769, 65_280, 65_535, 65_536] {
        assert!(reserve_layout(after).is_none());
    }
}
