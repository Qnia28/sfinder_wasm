#![allow(clippy::missing_safety_doc)]

#[cfg(any(target_arch = "wasm32", test))]
mod alloc;
mod cover;
mod enumeration;
mod runtime;
mod state;
mod stats;

pub use state::WasmSolver;

// The caller supplies readable storage for nonempty inputs.
unsafe fn raw_input_slice<'a, T>(ptr: *const T, len: usize) -> Option<&'a [T]> {
    if len == 0 {
        return Some(&[]);
    }
    if ptr.is_null() {
        return None;
    }
    core::alloc::Layout::array::<T>(len).ok()?;
    Some(unsafe { core::slice::from_raw_parts(ptr, len) })
}
