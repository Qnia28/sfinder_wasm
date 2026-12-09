#[cfg(feature = "diagnostics")]
thread_local! { static COUNTERS:std::cell::RefCell<[u64;20]>=const {std::cell::RefCell::new([0;20])}; }
#[inline]
pub(crate) fn add(kind: usize, value: u64) {
    #[cfg(feature = "diagnostics")]
    COUNTERS.with(|cell| {
        let mut counters = cell.borrow_mut();
        counters[kind] = counters[kind].saturating_add(value);
    });
    #[cfg(not(feature = "diagnostics"))]
    let _ = (kind, value);
}
#[cfg(feature = "diagnostics")]
#[unsafe(no_mangle)]
pub extern "C" fn batch_diagnostics_enabled() -> u32 {
    1
}
#[cfg(feature = "diagnostics")]
#[unsafe(no_mangle)]
pub extern "C" fn batch_diagnostics_reset() {
    COUNTERS.with(|cell| *cell.borrow_mut() = [0; 20]);
}
#[cfg(feature = "diagnostics")]
#[unsafe(no_mangle)]
pub extern "C" fn batch_diagnostics_get(kind: u32) -> u64 {
    COUNTERS.with(|cell| cell.borrow().get(kind as usize).copied().unwrap_or(0))
}
