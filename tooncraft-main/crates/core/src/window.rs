//! The window handed over from Kotlin, and the wgpu surface on it: the crate's only unsafe code.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use jni_sys::{JNIEnv, jclass, jlong, jobject};
use ndk::hardware_buffer_format::HardwareBufferFormat;
use ndk::native_window::NativeWindow;
use raw_window_handle::{AndroidDisplayHandle, AndroidNdkWindowHandle, RawDisplayHandle, RawWindowHandle};
use tooncraft_gpu::wgpu;

/// Windows acquired from Kotlin and not yet attached, by id.
static WINDOWS: Mutex<Vec<(u64, NativeWindow)>> = Mutex::new(Vec::new());
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Takes the window registered as `id`.
pub(crate) fn take(id: u64) -> Option<NativeWindow> {
    let mut windows = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
    let at = windows.iter().position(|(i, _)| *i == id)?;
    Some(windows.swap_remove(at).1)
}

/// `NativeWindows.acquire(surface: Surface): Long`: registers the surface's native window and
/// returns its id (0 if there is none).
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_artcraftandroid_tooncraft_canvas_NativeWindows_acquire(
    env: *mut JNIEnv,
    _class: jclass,
    surface: jobject,
) -> jlong {
    if env.is_null() || surface.is_null() {
        return 0;
    }
    // SAFETY: the JVM calls this with its own valid `env`, and the Kotlin declaration only takes an
    // `android.view.Surface`.
    let Some(window) = (unsafe { NativeWindow::from_surface(env, surface) }) else {
        log::error!("the canvas's surface gave no native window: the canvas can't be drawn in it");
        return 0;
    };
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    WINDOWS.lock().unwrap_or_else(|e| e.into_inner()).push((id, window));
    jlong::try_from(id).unwrap_or(0)
}

/// `NativeWindows.release(id: Long)`: lets go of a window that was never attached.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_artcraftandroid_tooncraft_canvas_NativeWindows_release(
    _env: *mut JNIEnv,
    _class: jclass,
    id: jlong,
) {
    if let Ok(id) = u64::try_from(id) {
        drop(take(id));
    }
}

/// A wgpu surface on `window`. The caller keeps `window` alive until the surface is dropped.
pub(crate) fn create_surface(
    instance: &wgpu::Instance,
    window: &NativeWindow,
) -> Result<wgpu::Surface<'static>, String> {
    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(RawDisplayHandle::Android(AndroidDisplayHandle::new())),
        raw_window_handle: RawWindowHandle::AndroidNdk(AndroidNdkWindowHandle::new(window.ptr().cast::<c_void>())),
    };
    // SAFETY: the handle is a live ANativeWindow, and the render thread, which owns both, drops
    // the surface before the window.
    unsafe { instance.create_surface_unsafe(target) }.map_err(|e| e.to_string())
}

/// Shows a frame drawn off the screen on `window`: its `pixels` (`size` pixels of 4 bytes: red,
/// green, blue and one unused; rows without padding) copied into the window's own next buffer,
/// which is then shown. For a window that takes no surface of the GPU's (see
/// `canvas_trouble::copies_frames`); no surface may be set up on it meanwhile, nor after.
pub(crate) fn show_copied(window: &NativeWindow, pixels: &[u8], size: (u32, u32)) -> Result<(), String> {
    let (Ok(width), Ok(height)) = (i32::try_from(size.0), i32::try_from(size.1)) else {
        return Err(format!("a frame of {}\u{d7}{} is larger than a window's buffer", size.0, size.1));
    };
    // (each frame: a surface tried on the window meanwhile sets its own)
    window
        .set_buffers_geometry(width, height, Some(HardwareBufferFormat::R8G8B8X8_UNORM))
        .map_err(|e| format!("the window's buffers took no {width}\u{d7}{height} of 4 bytes a pixel: {e}"))?;
    let mut buffer = window.lock(None).map_err(|e| format!("the window gave no buffer to copy into: {e}"))?;
    let (stride, shape, format) = (buffer.stride(), (buffer.width(), buffer.height()), buffer.format());
    let copied = match buffer.bytes() {
        Some(bytes) if format.bytes_per_pixel() == Some(4) => {
            tooncraft_gpu::copy_rows(pixels, size, bytes, stride, shape);
            Ok(())
        }
        _ => Err(format!("the window's buffer is in {format:?}, not 4 bytes a pixel")),
    };
    // (the buffer goes back to the window either way; ndk panics when the window refuses it, as
    // one let go of meanwhile does: caught, an error like the others)
    let shown = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || drop(buffer)));
    copied.and_then(|()| shown.map_err(|_| "the window took the buffer back with an error".to_owned()))
}
