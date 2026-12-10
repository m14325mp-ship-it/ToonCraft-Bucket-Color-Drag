//! A window's surface whose GPU device is lost while an image taken from it is held, on a real
//! window (Windows and Vulkan, a window never shown; skipped where there is none), the loss
//! simulated: the image, the device and the surface are let go of without a panic as the render
//! thread does after a loss, and the window takes a new surface and device after. An image
//! presented on the lost device stays held, and letting go of the surface then panics in wgpu:
//! caught, and the window still takes a new surface.

#![cfg(windows)]
#![allow(unsafe_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::num::NonZeroIsize;

use tooncraft_gpu::{Gpu, configure_surface, let_go_of_device_and_surface, let_go_of_image, lost_device_call, wgpu};
use windows::Win32::Foundation::{HINSTANCE, HWND};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_OVERLAPPED};
use windows::core::{PCWSTR, w};

/// A window that is never shown.
struct Hidden {
    hwnd: HWND,
    module: HINSTANCE,
}

impl Hidden {
    fn new() -> Option<Hidden> {
        let module: HINSTANCE = unsafe { GetModuleHandleW(PCWSTR::null()) }.ok()?.into();
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("lost surface test"),
                WS_OVERLAPPED,
                0,
                0,
                96,
                64,
                None,
                None,
                Some(module),
                None,
            )
        }
        .ok()?;
        Some(Hidden { hwnd, module })
    }

    /// A surface on the window, made by `instance`.
    fn surface(&self, instance: &wgpu::Instance) -> Result<wgpu::Surface<'static>, String> {
        let mut handle = wgpu::rwh::Win32WindowHandle::new(NonZeroIsize::new(self.hwnd.0 as isize).ok_or("no window")?);
        handle.hinstance = NonZeroIsize::new(self.module.0 as isize);
        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(wgpu::rwh::RawDisplayHandle::Windows(wgpu::rwh::WindowsDisplayHandle::new())),
            raw_window_handle: wgpu::rwh::RawWindowHandle::Win32(handle),
        };
        // (the window outlives every surface made on it here)
        unsafe { instance.create_surface_unsafe(target) }.map_err(|e| e.to_string())
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

/// A Vulkan device drawing into a new surface on `window`, configured, and an image taken from
/// it; none where there is no Vulkan or the surface or image can't be had.
fn set_up(window: &Hidden) -> Option<(Gpu, wgpu::Surface<'static>, wgpu::SurfaceTexture)> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(desc);
    let surface = window.surface(&instance).map_err(|e| eprintln!("skipped: {e}")).ok()?;
    let gpu = Gpu::for_surface(instance, &surface).map_err(|e| eprintln!("skipped: {e}")).ok()?;
    let mut config = surface.get_default_config(&gpu.adapter, 96, 64)?;
    config.present_mode = wgpu::PresentMode::Fifo;
    if !configure_surface(&gpu.device, &surface, &config) {
        eprintln!("skipped: the surface refused its setup");
        return None;
    }
    match surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => Some((gpu, surface, f)),
        _ => {
            eprintln!("skipped: no image from the surface");
            None
        }
    }
}

/// Draws `frame` (cleared) and sends the work, as a frame does before it is presented.
fn draw_into(gpu: &Gpu, frame: &wgpu::SurfaceTexture) {
    let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
    let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    }));
    gpu.queue.submit([encoder.finish()]);
}

/// A new surface and device on `window` draw: an image taken, drawn into and presented, without
/// an error; then they are let go of.
fn window_draws_again(window: &Hidden) {
    let (gpu, surface, frame) = set_up(window).expect("a new surface and device on the same window");
    assert!(!gpu.watch.is_lost());
    draw_into(&gpu, &frame);
    gpu.queue.present(frame);
    assert_eq!(gpu.watch.errors(), 0);
    assert!(let_go_of_device_and_surface(gpu, surface));
}

#[test]
fn a_lost_devices_image_and_surface_are_let_go_of_without_a_panic() {
    let Some(window) = Hidden::new() else {
        eprintln!("skipped: no window");
        return;
    };
    // lost before the image was drawn into: the image let go of without the device, then the
    // device and surface, all without a panic
    let Some((gpu, surface, frame)) = set_up(&window) else { return };
    gpu.simulate_loss();
    let_go_of_image(frame, &gpu.watch);
    assert!(let_go_of_device_and_surface(gpu, surface), "let go of without a panic");
    window_draws_again(&window);

    // lost as the frame was sent (the render thread's commonest): the work in flight holds the
    // image until the queue goes, which goes first
    let (gpu, surface, frame) = set_up(&window).unwrap();
    draw_into(&gpu, &frame);
    gpu.simulate_loss();
    let_go_of_image(frame, &gpu.watch);
    assert!(let_go_of_device_and_surface(gpu, surface), "let go of without a panic");
    window_draws_again(&window);

    // lost just before the image is presented (between the thread's look and its present):
    // wgpu refuses the present and keeps the image held, and letting go of the surface panics in
    // wgpu (what took the render thread down); the panic is caught, and the swapchain is let go
    // of as it unwinds: the window takes a new one
    let (gpu, surface, frame) = set_up(&window).unwrap();
    draw_into(&gpu, &frame);
    gpu.simulate_loss();
    gpu.queue.present(frame);
    let calm = lost_device_call(|| let_go_of_device_and_surface(gpu, surface));
    println!("presented on the lost device, then let go of: {calm:?} (Some(false): wgpu's panic, caught)");
    assert_eq!(calm, Some(false), "wgpu now lets go of a lost device's presented image: this case is calm");
    window_draws_again(&window);
}
