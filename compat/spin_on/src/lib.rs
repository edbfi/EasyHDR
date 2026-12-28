//! Synchronous polling for Slint's compiler and Skia renderer.

#![forbid(unsafe_code)]
#![no_std]

use core::task::{Context, Waker};

/// Poll continuously, including when a pending future does not wake the caller.
pub fn spin_on<F: Future>(future: F) -> F::Output {
    let mut future = core::pin::pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let core::task::Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        core::hint::spin_loop();
    }
}
