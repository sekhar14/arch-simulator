//! The engine for the browser: JSON in, JSON out, through shared memory.
//!
//! The page calls `engine_alloc`, writes a request, calls `engine_run`, reads the answer
//! and gives both buffers back with `engine_free`. No binding generator is needed.

use archsim_engine::api;
use std::sync::atomic::AtomicBool;

#[no_mangle]
pub extern "C" fn engine_alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()) as *mut u8
}

/// # Safety
/// `ptr` and `len` must come from `engine_alloc` or `engine_run`, and be used once.
#[no_mangle]
pub unsafe extern "C" fn engine_free(ptr: *mut u8, len: usize) {
    drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)));
}

/// Returns the answer's address in the high 32 bits and its length in the low.
///
/// # Safety
/// `ptr` and `len` must describe a buffer from `engine_alloc`.
#[no_mangle]
pub unsafe extern "C" fn engine_run(ptr: *const u8, len: usize) -> u64 {
    let out = api::answer(std::slice::from_raw_parts(ptr, len), &AtomicBool::new(false))
        .unwrap_or_default()
        .into_boxed_slice();
    let n = out.len() as u64;
    ((Box::into_raw(out) as *mut u8 as usize as u64) << 32) | n
}
