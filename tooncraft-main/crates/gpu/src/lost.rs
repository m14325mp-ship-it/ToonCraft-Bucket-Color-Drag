//! A device its driver lost, met without a panic taking a thread down.
//!
//! wgpu answers a few calls on a lost device with a panic rather than an error: a wait on it
//! (`Device::poll`: the wait that finds the loss panics too, so looking first isn't enough), and
//! letting go of a surface while an image taken from it is still held. On a lost device wgpu's
//! present and discard of a window image both refuse and keep the image held, and the surface's
//! swapchain then panics as it is let go of ("a SwapchainAcquireSemaphore still in use").
//!
//! So such calls run with their panic caught ([`lost_device_call`]), told by the app's panic hook
//! as the device's loss rather than as a crash ([`in_lost_device_call`]); a window image on a
//! lost device is let go of the way wgpu does while a panic unwinds, which needs no device
//! ([`let_go_of_image`]); and a device is let go of with its surface in the order that lets go of
//! the image a lost device's work in flight still holds ([`let_go_of_device_and_surface`]).

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use crate::{DeviceWatch, Gpu};

thread_local! {
    // (const already: clippy asks for it all the same where the target's thread locals aren't
    // native, Android's)
    #[allow(clippy::missing_const_for_thread_local)]
    static IN_CALL: Cell<bool> = const { Cell::new(false) };
}

/// Runs `call`, a call into wgpu that may answer a lost device with a panic, with that panic
/// caught: none when it panicked. While it runs, [`in_lost_device_call`] says so on this thread.
pub fn lost_device_call<T>(call: impl FnOnce() -> T) -> Option<T> {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            IN_CALL.with(|c| c.set(self.0));
        }
    }
    let _restore = Restore(IN_CALL.with(|c| c.replace(true)));
    catch_unwind(AssertUnwindSafe(call)).ok()
}

/// Whether this thread is in a [`lost_device_call`]: a panic now is wgpu's answer to a lost
/// device, caught as it ends; the app's panic hook tells it as such, not as a crash.
pub fn in_lost_device_call() -> bool {
    IN_CALL.with(Cell::get)
}

/// Lets go of `frame`, a window image taken from a surface and not presented. On a lost device
/// (`watch`) it is let go of as wgpu does while a panic unwinds (no device needed: its discard
/// and present refuse on a lost device and keep the image held); otherwise discarded.
pub fn let_go_of_image(frame: wgpu::SurfaceTexture, watch: &DeviceWatch) {
    if watch.is_lost() {
        drop_unwinding(frame);
    } else {
        drop(frame);
    }
}

/// Lets go of `surface`, after the images taken from it. Whether that went without a panic: one
/// from wgpu (an image a lost device kept held) is caught and told as a warning; the surface's
/// swapchain is let go of all the same as the panic unwinds, so its window takes a new one.
pub fn let_go_of_surface(surface: wgpu::Surface<'_>) -> bool {
    let calm = lost_device_call(move || drop(surface)).is_some();
    if !calm {
        log::warn!("letting go of the window's surface on the lost GPU device panicked in wgpu: caught");
    }
    calm
}

/// Lets go of `gpu` and `surface`, the surface configured on it, as the render thread does when it
/// stops or its device is lost; whether without a panic. The queue goes first: a lost device's work
/// in flight never finishes, and holds the window's last image drawn until the queue goes. Then the
/// surface ([`let_go_of_surface`]), then the device.
pub fn let_go_of_device_and_surface(gpu: Gpu, surface: wgpu::Surface<'_>) -> bool {
    let Gpu { instance, adapter, device, queue, watch: _ } = gpu;
    let queue_calm = lost_device_call(move || drop(queue)).is_some();
    if !queue_calm {
        log::warn!("letting go of the lost GPU device's queue panicked in wgpu: caught");
    }
    let surface_calm = let_go_of_surface(surface);
    drop(device);
    drop(adapter);
    drop(instance);
    queue_calm && surface_calm
}

/// Drops `value` while this thread unwinds a panic of its own, caught at once (one the panic
/// hook is never told of): what `value`'s drop does while a panic unwinds, it does now.
pub fn drop_unwinding<T>(value: T) {
    let _ = catch_unwind(AssertUnwindSafe(move || unwind_holding(value)));
}

/// Unwinds holding `value`, which is dropped on the way.
fn unwind_holding<T>(value: T) {
    let _held = value;
    resume_unwind(Box::new("letting go as if unwinding"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Says, as it is dropped, whether the thread was unwinding a panic.
    struct Sees(Arc<AtomicBool>);
    impl Drop for Sees {
        fn drop(&mut self) {
            self.0.store(std::thread::panicking(), Ordering::SeqCst);
        }
    }

    #[test]
    fn a_value_dropped_unwinding_sees_a_panic_unwind_and_none_escapes() {
        let saw = Arc::new(AtomicBool::new(false));
        drop_unwinding(Sees(Arc::clone(&saw)));
        assert!(saw.load(Ordering::SeqCst), "dropped while the thread unwound");
        assert!(!std::thread::panicking(), "and the unwinding over after");
        // dropped plainly, it sees none
        drop(Sees(Arc::clone(&saw)));
        assert!(!saw.load(Ordering::SeqCst));
    }

    #[test]
    fn a_lost_device_calls_panic_is_caught_and_said_while_it_runs() {
        assert!(!in_lost_device_call());
        assert_eq!(lost_device_call(in_lost_device_call), Some(true));
        assert!(!in_lost_device_call(), "said only while it runs");
        let caught = lost_device_call(|| -> u32 {
            assert!(in_lost_device_call());
            std::panic::panic_any("Error in Device::poll: Validation Error\n\nCaused by:\n  Parent device is lost")
        });
        assert_eq!(caught, None);
        assert!(!in_lost_device_call(), "nor after a panic");
        // nested: the outer call's still said after the inner ends
        assert_eq!(lost_device_call(|| lost_device_call(|| ()).map(|()| in_lost_device_call())), Some(Some(true)));
    }
}
