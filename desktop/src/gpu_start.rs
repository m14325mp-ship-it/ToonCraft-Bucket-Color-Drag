//! The window's graphics backend at the start (the core's `applog::desktop_start` decides): the
//! order to try them in, the GPU start record kept as each gets further, the app started again on
//! the next backend after a crash before the first frame (a panic, or a crash in a driver), and a
//! message when none can start.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use tooncraft_core::applog::desktop_start::{self, Stage, Start, System};
use wgpu::Backend;

/// The argument a start made again after a crash is given: how many backends were tried.
const TRIED_ARG: &str = "--gpu-tried=";

/// For tests: backends (by name, as `Vulkan,Dx12`) whose device is refused as if it couldn't be
/// made, and those that crash (a panic) once made, before their first frame.
const FAIL_ENV: &str = "TOONCRAFT_TEST_GPU_FAIL";
const CRASH_ENV: &str = "TOONCRAFT_TEST_GPU_CRASH";

/// The backends in the order to try them, and the key the record is kept with.
pub struct Plan {
    pub order: Vec<Backend>,
    key: String,
}

/// The backend being started (its index in the order, plus one) while it has shown no frame; 0
/// once it has, or before any.
static STARTING: AtomicUsize = AtomicUsize::new(0);

/// The command line that starts the app again on the next backend, made as each backend is tried
/// (UTF-16, ending in a nul): a crash in a driver may happen holding the memory's lock, so nothing
/// is made as it is used.
static AGAIN: Mutex<Vec<u16>> = Mutex::new(Vec::new());

/// The plan for this start (made once): on Windows on x86, the GPUs Direct3D 12 lists say which
/// one draws (an Intel integrated one starts on Direct3D 12) and its driver.
pub fn plan() -> &'static Plan {
    static PLAN: OnceLock<Plan> = OnceLock::new();
    PLAN.get_or_init(|| {
        let system = System::this();
        let gpus: Vec<wgpu::AdapterInfo> = if system == System::Windows {
            let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
            desc.backends = wgpu::Backends::DX12;
            let instance = wgpu::Instance::new(desc);
            pollster::block_on(instance.enumerate_adapters(wgpu::Backends::DX12))
                .iter()
                .map(wgpu::Adapter::get_info)
                .collect()
        } else {
            Vec::new()
        };
        let kinds: Vec<_> = gpus.iter().map(|g| (g.vendor, g.device_type)).collect();
        let picked = desktop_start::picked_gpu(&kinds);
        let gpu = gpus.iter().find(|g| Some((g.vendor, g.device_type)) == picked);
        let order = order_for(system, picked);
        if let Some(g) = gpu {
            log::info!(
                "the GPU to draw with is {} (vendor {:#06x}, driver {}): the backends in the order {order:?}",
                g.name,
                g.vendor,
                g.driver_info
            );
        }
        let driver = gpu.map_or("", |g| g.driver_info.as_str());
        let key = desktop_start::record_key(env!("TOONCRAFT_VERSION"), &this_build(), driver);
        Plan { order, key }
    })
}

/// The backends to try on `system` drawing with `picked`, of those this build has.
fn order_for(system: System, picked: Option<(u32, wgpu::DeviceType)>) -> Vec<Backend> {
    desktop_start::only_built(desktop_start::backend_order(system, picked), wgpu::Instance::enabled_backend_features())
}

/// This app file, as a number of its own (its size and when it was written): a nightly keeps the
/// version of the release before.
fn this_build() -> String {
    let stamp = std::env::current_exe().and_then(std::fs::metadata).ok().map(|m| {
        let at = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        format!("{}-{}", m.len(), at.map_or(0, |d| d.as_secs()))
    });
    stamp.unwrap_or_default()
}

/// How many backends a start made again after a crash had tried (its argument); none for a start
/// of the person's.
fn tried() -> Option<usize> {
    std::env::args().skip(1).find_map(|a| a.strip_prefix(TRIED_ARG).and_then(|n| n.parse().ok()))
}

/// The backend to start from, of the plan's order (the record left by the run before read for
/// it); none when every one was tried and crashed.
pub fn first(plan: &Plan) -> Option<usize> {
    let record = record_path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    match desktop_start::start_at(&record, &plan.key, &plan.order, tried()) {
        Start::At(index, why) => {
            if let Some(why) = why {
                log::warn!("{why}");
            }
            Some(index)
        }
        Start::NoneLeft => None,
    }
}

fn record_path() -> Option<std::path::PathBuf> {
    tooncraft_core::applog::log_folder().map(|d| d.join(tooncraft_core::applog::GPU_START_RECORD))
}

fn keep(stage: Stage, index: usize, name: &str) {
    let plan = plan();
    let Some(backend) = plan.order.get(index) else { return };
    let Some(path) = record_path() else { return };
    // (not written whole: a record cut short by a crash still says it was being written)
    if let Err(e) = std::fs::write(path, desktop_start::record_text(stage, *backend, name, &plan.key)) {
        log::warn!("the GPU start record: {e}");
    }
}

/// Backend `index` of the plan's order is about to make the window's device: kept as trying, and
/// the app starts again on the next if it crashes before its first frame. An error if a test
/// refuses it.
pub fn trying(index: usize, backend: Backend) -> Result<(), String> {
    log::info!("trying graphics backend {backend:?}");
    keep(Stage::Trying, index, "");
    STARTING.store(index + 1, Ordering::Release);
    let again = command_line(&args_again(index + 1));
    if let Ok(mut line) = AGAIN.lock() {
        *line = again;
    }
    if named_in(FAIL_ENV, backend) {
        return Err("refused for a test".to_owned());
    }
    Ok(())
}

/// The device of backend `index` is made, on the GPU `gpu`.
/// (A test may ask it to crash here.)
#[allow(clippy::panic)]
pub fn made(index: usize, gpu: &wgpu::AdapterInfo) {
    keep(Stage::Made, index, &gpu.name);
    if named_in(CRASH_ENV, gpu.backend) {
        panic!("a test's crash on {:?} before its first frame", gpu.backend);
    }
}

/// The device of backend `index` has shown a frame: the start is over.
pub fn drew(index: usize, gpu: &wgpu::AdapterInfo) {
    STARTING.store(0, Ordering::Release);
    keep(Stage::Drew, index, &gpu.name);
}

fn named_in(var: &str, backend: Backend) -> bool {
    std::env::var(var).is_ok_and(|v| v.split(',').any(|n| n.trim().eq_ignore_ascii_case(&format!("{backend:?}"))))
}

/// The app's arguments for a start again after `tried` backends: its own (a project or picture to
/// open), without a start's count before.
fn args_again(tried: usize) -> Vec<String> {
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let own = std::env::args().skip(1).filter(|a| !a.starts_with(TRIED_ARG));
    std::iter::once(exe).chain(own).chain([format!("{TRIED_ARG}{tried}")]).collect()
}

/// `args` as a Windows command line (each quoted, as programs read them back), UTF-16, ending in a
/// nul.
fn command_line(args: &[String]) -> Vec<u16> {
    let mut line = String::new();
    for arg in args {
        if !line.is_empty() {
            line.push(' ');
        }
        line.push('"');
        let mut slashes = 0;
        for c in arg.chars() {
            match c {
                '\\' => slashes += 1,
                '"' => {
                    line.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                    slashes = 0;
                }
                _ => {
                    line.extend(std::iter::repeat_n('\\', slashes));
                    slashes = 0;
                }
            }
            if c != '\\' {
                line.push(c);
            }
        }
        line.extend(std::iter::repeat_n('\\', slashes * 2));
        line.push('"');
    }
    line.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A crash (a panic, or one in native code) before the first frame: the app is started again on
/// the next backend (once a crash). Takes no memory on Windows.
pub fn crashed() {
    let tried = STARTING.swap(0, Ordering::AcqRel);
    if tried == 0 {
        return;
    }
    let Ok(mut line) = AGAIN.try_lock() else { return };
    if line.is_empty() {
        return;
    }
    start_again(&mut line, tried);
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn start_again(line: &mut [u16], _tried: usize) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        CreateProcessW, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOW,
    };
    use windows::core::{PCWSTR, PWSTR};
    let info =
        STARTUPINFOW { cb: u32::try_from(std::mem::size_of::<STARTUPINFOW>()).unwrap_or(0), ..Default::default() };
    let mut process = PROCESS_INFORMATION::default();
    // SAFETY: a command line ending in a nul that the call may write into, and the two structures
    // it reads and fills
    let started = unsafe {
        CreateProcessW(
            PCWSTR::null(),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            false,
            PROCESS_CREATION_FLAGS(0),
            None,
            PCWSTR::null(),
            &info,
            &mut process,
        )
    };
    if started.is_ok() {
        // SAFETY: the handles the call gave, closed once
        unsafe {
            let _ = CloseHandle(process.hProcess);
            let _ = CloseHandle(process.hThread);
        }
        crate::crash::told("the app started again on the next graphics backend");
    }
}

#[cfg(not(windows))]
fn start_again(_line: &mut [u16], tried: usize) {
    let args = args_again(tried);
    if let Some((exe, rest)) = args.split_first()
        && std::process::Command::new(exe).args(rest).spawn().is_ok()
    {
        log::warn!("the app started again on the next graphics backend");
    }
}

/// Says no backend could start the window (`why`), with where the log is (`log`), and waits for
/// the person to close the message.
pub fn tell_none(why: &str, log: &Path) {
    log::error!("no graphics backend could start the window: {why}");
    log::logger().flush();
    let text = desktop_start::no_gpu_text(why, &log.display().to_string());
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("ToonCraft")
        .set_description(text)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(args: &[&str]) -> String {
        let wide = command_line(&args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>());
        String::from_utf16(wide.strip_suffix(&[0]).unwrap_or_default()).unwrap_or_default()
    }

    #[test]
    fn the_command_line_quotes_each_argument() {
        assert_eq!(
            line(&["C:\\Program Files\\ToonCraft\\tooncraft.exe", "--gpu-tried=1"]),
            "\"C:\\Program Files\\ToonCraft\\tooncraft.exe\" \"--gpu-tried=1\""
        );
        // a quote inside, and slashes before the closing quote, doubled as programs read them back
        assert_eq!(line(&["a \"b\"", "C:\\dir\\"]), "\"a \\\"b\\\"\" \"C:\\dir\\\\\"");
        assert_eq!(line(&["x\\\\\"y"]), "\"x\\\\\\\\\\\"y\"");
        assert_eq!(command_line(&[]), [0]);
    }

    /// The order lists only backends this build can make; on Windows and Linux OpenGL is one of
    /// them (the try left where Vulkan and Direct3D 12 can't start).
    #[test]
    fn the_order_lists_only_backends_this_build_can_make() {
        use wgpu::DeviceType::{DiscreteGpu, IntegratedGpu};
        let built = wgpu::Instance::enabled_backend_features();
        let gpus = [None, Some((0x10de, DiscreteGpu)), Some((desktop_start::INTEL, IntegratedGpu))];
        for picked in gpus {
            let order = order_for(System::this(), picked);
            assert!(!order.is_empty(), "{picked:?}");
            assert!(order.iter().all(|&b| built.contains(wgpu::Backends::from(b))), "{order:?} of {built:?}");
            if System::this() != System::Mac {
                assert!(order.contains(&Backend::Gl), "{order:?}");
            }
        }
    }

    #[test]
    fn a_start_again_drops_the_count_before() {
        let args = args_again(2);
        assert_eq!(args.last().map(String::as_str), Some("--gpu-tried=2"));
        assert_eq!(args.iter().filter(|a| a.starts_with(TRIED_ARG)).count(), 1);
    }
}
