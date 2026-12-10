//! Which graphics backend the desktop's window starts on. Each is tried in an order of its own
//! for the system (and, on Windows, the GPU); one whose device can't be made gives way to the next
//! at once, and one the app crashed or hung on before its first frame gives way to the next at the
//! app's next start (the app starts itself again after such a crash). The GPU start record in the
//! log's folder keeps the stage the latest start got to, with the build and the GPU's driver it
//! was kept by: a new build or driver starts from the first again.

use tooncraft_gpu::wgpu::{Backend, Backends, DeviceType};

/// Intel's PCI vendor number, as its GPUs give it.
pub const INTEL: u32 = 0x8086;

/// The system the desktop app runs on, as the backends' order sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    /// Windows on x86 (x64 or 32-bit).
    Windows,
    /// Windows on ARM: Direct3D 12 is its own drivers' way.
    WindowsArm,
    Linux,
    Mac,
}

impl System {
    /// The system this was built for.
    pub fn this() -> System {
        if cfg!(all(windows, target_arch = "aarch64")) {
            System::WindowsArm
        } else if cfg!(windows) {
            System::Windows
        } else if cfg!(target_os = "macos") {
            System::Mac
        } else {
            System::Linux
        }
    }
}

/// The order to try the backends in on `system`, drawing with `gpu` (its vendor and type, of
/// those [`picked_gpu`] picks; none if unknown). On Windows: Vulkan, then Direct3D 12, then
/// OpenGL, except on an Intel integrated GPU, whose Vulkan drivers are the ones that crash (and
/// chips before the 6th generation have none), where Direct3D 12 comes first and Vulkan last.
pub fn backend_order(system: System, gpu: Option<(u32, DeviceType)>) -> Vec<Backend> {
    match system {
        System::Windows if gpu == Some((INTEL, DeviceType::IntegratedGpu)) => {
            vec![Backend::Dx12, Backend::Gl, Backend::Vulkan]
        }
        System::Windows => vec![Backend::Vulkan, Backend::Dx12, Backend::Gl],
        System::WindowsArm => vec![Backend::Dx12, Backend::Vulkan, Backend::Gl],
        System::Linux => vec![Backend::Vulkan, Backend::Gl],
        System::Mac => vec![Backend::Metal],
    }
}

/// Of `order`, the backends this build can make (`built`, those wgpu was built with): a start never
/// tries one that isn't there.
pub fn only_built(order: Vec<Backend>, built: Backends) -> Vec<Backend> {
    order.into_iter().filter(|&b| built.contains(Backends::from(b))).collect()
}

/// The GPU the window draws with, of `gpus` (vendor and type, as listed): the first discrete one,
/// else the first integrated one, as a device made for high performance picks it; none if all are
/// software or unknown.
pub fn picked_gpu(gpus: &[(u32, DeviceType)]) -> Option<(u32, DeviceType)> {
    let first = |kind| gpus.iter().copied().find(|&(_, t)| t == kind);
    first(DeviceType::DiscreteGpu).or_else(|| first(DeviceType::IntegratedGpu))
}

/// How far a backend got in the window's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Its device being made.
    Trying,
    /// Its device made, no frame shown yet.
    Made,
    /// A frame drawn and shown with it.
    Drew,
}

/// The key a record is kept with: the version, the build (`build`: one number for each app file,
/// as a nightly keeps the version of the release before) and the GPU's driver (`driver`).
pub fn record_key(version: &str, build: &str, driver: &str) -> String {
    format!("ToonCraft {version} (desktop), build {build}, driver {driver}")
}

/// The record's text: `backend` got to `stage` (on the GPU `name`), kept with `key` (see
/// [`record_key`]).
pub fn record_text(stage: Stage, backend: Backend, name: &str, key: &str) -> String {
    let stage = match stage {
        Stage::Trying => format!("{backend:?} trying"),
        Stage::Made => format!("{backend:?} made ({name})"),
        Stage::Drew => format!("{backend:?} drew ({name})"),
    };
    format!("{stage}\n{key}\n")
}

/// A record's backend and stage, if it is one of [`record_text`]'s kept with `key`.
fn read_record<'a>(text: &'a str, key: &str) -> Option<(&'a str, Stage)> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let (stage, kept) = (lines.next()?, lines.next()?);
    if kept != key {
        return None;
    }
    let (backend, rest) = stage.split_once(' ')?;
    let stage = if rest == "trying" {
        Stage::Trying
    } else if rest.starts_with("made (") {
        Stage::Made
    } else if rest.starts_with("drew (") {
        Stage::Drew
    } else {
        return None;
    };
    Some((backend, stage))
}

/// Where a start begins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// From the backend at this index of the order; with what to tell the log, if anything.
    At(usize, Option<String>),
    /// Every backend was tried and failed: none is tried again in this start.
    NoneLeft,
}

/// Where this start begins, of `order`: after `tried` backends when the app started itself again
/// as one crashed; else after the backend the record (`record`, kept with `key`) says the app
/// crashed or hung on before its first frame; else on the one that drew; else from the first. A
/// record of another build or driver starts from the first again, as does one that says the last
/// in the order failed (the next start gives them all another chance).
pub fn start_at(record: &str, key: &str, order: &[Backend], tried: Option<usize>) -> Start {
    if let Some(tried) = tried {
        return if tried < order.len() {
            Start::At(tried, Some(format!("started again after a crash: {} tried", tried)))
        } else {
            Start::NoneLeft
        };
    }
    if record.trim().is_empty() {
        return Start::At(0, None);
    }
    let Some((backend, stage)) = read_record(record, key) else {
        return Start::At(
            0,
            Some("the GPU start record was kept by another build or driver: from the first".to_owned()),
        );
    };
    let Some(at) = order.iter().position(|b| format!("{b:?}") == backend) else {
        return Start::At(0, None);
    };
    match (stage, order.get(at + 1)) {
        (Stage::Drew, _) => Start::At(at, None),
        (_, Some(next)) => Start::At(
            at + 1,
            Some(format!(
                "the last start stopped on {backend} before its first frame (a crash or a hang): {next:?} first"
            )),
        ),
        (_, None) => Start::At(
            0,
            Some(format!("the last start stopped on {backend}, the last backend: every one gets another try")),
        ),
    }
}

/// The message shown when no backend could start the window, with why (`why`) and where the log is
/// (`log`).
pub fn no_gpu_text(why: &str, log: &str) -> String {
    format!(
        "ToonCraft couldn't start its graphics on this computer ({why}).\n\nUpdating the graphics driver may \
         help. The log of this start, to send with a report, is at:\n{log}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "ToonCraft 0.0.9 (desktop), build 123-456, driver 31.0.101.5382";

    fn left(stage: Stage, backend: Backend) -> String {
        record_text(stage, backend, "Intel(R) UHD Graphics 620", KEY)
    }

    #[test]
    fn windows_tries_vulkan_then_dx12_then_gl() {
        let nvidia = Some((0x10de, DeviceType::DiscreteGpu));
        assert_eq!(backend_order(System::Windows, nvidia), [Backend::Vulkan, Backend::Dx12, Backend::Gl]);
        assert_eq!(backend_order(System::Windows, None), [Backend::Vulkan, Backend::Dx12, Backend::Gl]);
        // Intel's discrete Arc keeps the order
        let arc = Some((INTEL, DeviceType::DiscreteGpu));
        assert_eq!(backend_order(System::Windows, arc), [Backend::Vulkan, Backend::Dx12, Backend::Gl]);
    }

    #[test]
    fn intel_integrated_starts_on_dx12_and_tries_vulkan_last() {
        let intel = Some((INTEL, DeviceType::IntegratedGpu));
        assert_eq!(backend_order(System::Windows, intel), [Backend::Dx12, Backend::Gl, Backend::Vulkan]);
        assert_eq!(backend_order(System::WindowsArm, None), [Backend::Dx12, Backend::Vulkan, Backend::Gl]);
        assert_eq!(backend_order(System::Linux, intel), [Backend::Vulkan, Backend::Gl]);
        assert_eq!(backend_order(System::Mac, None), [Backend::Metal]);
    }

    #[test]
    fn a_backend_the_build_lacks_is_left_out_of_the_order() {
        let order = backend_order(System::Windows, None);
        assert_eq!(only_built(order.clone(), Backends::VULKAN | Backends::DX12), [Backend::Vulkan, Backend::Dx12]);
        let intel = backend_order(System::Windows, Some((INTEL, DeviceType::IntegratedGpu)));
        assert_eq!(only_built(intel, Backends::DX12 | Backends::GL), [Backend::Dx12, Backend::Gl]);
        assert_eq!(only_built(order.clone(), Backends::all()), order);
        assert!(only_built(order, Backends::empty()).is_empty());
    }

    #[test]
    fn the_gpu_picked_is_the_first_discrete_else_integrated() {
        use DeviceType::{Cpu, DiscreteGpu, IntegratedGpu};
        let laptop = [(INTEL, IntegratedGpu), (0x10de, DiscreteGpu), (0x1414, Cpu)];
        assert_eq!(picked_gpu(&laptop), Some((0x10de, DiscreteGpu)));
        assert_eq!(picked_gpu(&[(0x1414, Cpu), (INTEL, IntegratedGpu)]), Some((INTEL, IntegratedGpu)));
        assert_eq!(picked_gpu(&[(0x1414, Cpu)]), None);
        assert_eq!(picked_gpu(&[]), None);
    }

    #[test]
    fn records_read_back_with_their_key_only() {
        assert_eq!(read_record(&left(Stage::Trying, Backend::Vulkan), KEY), Some(("Vulkan", Stage::Trying)));
        assert_eq!(read_record(&left(Stage::Made, Backend::Dx12), KEY), Some(("Dx12", Stage::Made)));
        assert_eq!(read_record(&left(Stage::Drew, Backend::Gl), KEY), Some(("Gl", Stage::Drew)));
        assert_eq!(record_text(Stage::Made, Backend::Dx12, "A", "k"), "Dx12 made (A)\nk\n");
        // another build, another driver, the tablet's record, a record cut short, nothing
        let other = record_key("0.0.9", "123-457", "31.0.101.5382");
        assert_eq!(read_record(&left(Stage::Drew, Backend::Gl), &other), None);
        assert_eq!(read_record(&left(Stage::Drew, Backend::Gl), &record_key("0.0.9", "123-456", "32.0")), None);
        assert_eq!(read_record("Vulkan made (Adreno 750)\nToonCraft 0.0.9\n", KEY), None);
        assert_eq!(read_record("Vulkan tr", KEY), None);
        assert_eq!(read_record(&format!("Vulkan dancing\n{KEY}\n"), KEY), None);
        assert_eq!(read_record("", KEY), None);
        // (Windows' line ends read the same)
        assert_eq!(read_record(&format!("Dx12 drew (A)\r\n{KEY}\r\n"), KEY), Some(("Dx12", Stage::Drew)));
    }

    #[test]
    fn a_start_that_crashed_or_hung_moves_on_to_the_next() {
        let order = backend_order(System::Windows, None);
        let at = |record: &str| match start_at(record, KEY, &order, None) {
            Start::At(i, _) => Some(i),
            Start::NoneLeft => None,
        };
        // nothing kept: the first
        assert_eq!(at(""), Some(0));
        // a crash or hang as Vulkan's device was made, or after it before the first frame
        assert_eq!(at(&left(Stage::Trying, Backend::Vulkan)), Some(1));
        assert_eq!(at(&left(Stage::Made, Backend::Vulkan)), Some(1));
        assert_eq!(at(&left(Stage::Made, Backend::Dx12)), Some(2));
        // one that drew is kept
        assert_eq!(at(&left(Stage::Drew, Backend::Dx12)), Some(1));
        assert_eq!(at(&left(Stage::Drew, Backend::Gl)), Some(2));
        // the last failed: all of them again from the first
        assert_eq!(at(&left(Stage::Made, Backend::Gl)), Some(0));
        assert_eq!(at(&left(Stage::Trying, Backend::Gl)), Some(0));
        // a new build or driver: from the first, even after one that drew
        let other = record_text(Stage::Drew, Backend::Gl, "A", &record_key("0.0.10", "1-2", "31.0.101.5382"));
        assert_eq!(at(&other), Some(0));
        // a backend not in this order (Metal's record carried over): the first
        assert_eq!(at(&left(Stage::Drew, Backend::Metal)), Some(0));
        // on an Intel integrated GPU a Vulkan that crashed is the last: from the first again
        let intel = backend_order(System::Windows, Some((INTEL, DeviceType::IntegratedGpu)));
        assert_eq!(
            start_at(&left(Stage::Made, Backend::Vulkan), KEY, &intel, None),
            Start::At(
                0,
                Some("the last start stopped on Vulkan, the last backend: every one gets another try".to_owned())
            )
        );
        assert!(matches!(start_at(&left(Stage::Made, Backend::Dx12), KEY, &intel, None), Start::At(1, Some(_))));
    }

    #[test]
    fn a_start_again_after_a_crash_goes_on_from_where_it_was() {
        let order = backend_order(System::Windows, None);
        // (the record is not read then: the crash's start says how far it got)
        let drew = left(Stage::Drew, Backend::Vulkan);
        assert!(matches!(start_at(&drew, KEY, &order, Some(1)), Start::At(1, Some(_))));
        assert!(matches!(start_at("", KEY, &order, Some(2)), Start::At(2, Some(_))));
        assert_eq!(start_at("", KEY, &order, Some(3)), Start::NoneLeft);
        assert_eq!(start_at("", KEY, &order, Some(9)), Start::NoneLeft);
    }

    #[test]
    fn the_message_names_the_log() {
        let text = no_gpu_text("no GPU", "C:\\Users\\a\\AppData\\Roaming\\ToonCraft\\tooncraft.log");
        assert!(text.contains("(no GPU)"));
        assert!(text.ends_with("ToonCraft\\tooncraft.log"));
    }
}
