//! What Caramel found on the machine it runs on, for Settings > Playback (CAR-320): the
//! video chip, the processor and the memory, and whether Caramel uses each of them.
//!
//! Everything is read on this machine and only handed to the signed-in admin who asks:
//! nothing leaves the server.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use caramel_core::CaramelResult;
use caramel_streamer::remux::video_transcode::{
    HardwareSetting, VideoChipReport, hardware_setting_now, set_video_chip_preference,
    video_chip_set_by_environment,
};
use serde::Serialize;

/// Presence of this file in the data directory turns the video chip on from Settings. The
/// Synology package script reads it too, to start the build that can load the chip drivers.
const CHIP_ON_FILENAME: &str = ".video_chip_on";
/// Presence of this file turns the video chip off from Settings (also a proven one).
const CHIP_OFF_FILENAME: &str = ".video_chip_off";

/// The Settings switch of the video chip: `Some(true)` on, `Some(false)` off, `None` never
/// touched (the default applies).
#[must_use]
pub fn video_chip_preference(data_dir: &Path) -> Option<bool> {
    if data_dir.join(CHIP_OFF_FILENAME).exists() {
        Some(false)
    } else if data_dir.join(CHIP_ON_FILENAME).exists() {
        Some(true)
    } else {
        None
    }
}

/// Reads the Settings switch from `data_dir` and hands it to the video conversions. Called
/// once at start-up.
pub fn load_video_chip_preference(data_dir: &Path) {
    set_video_chip_preference(video_chip_preference(data_dir));
}

/// Turns the video chip on or off from Settings, from the next video conversion on.
///
/// # Errors
/// Returns an I/O error if the flag file cannot be written or removed.
pub fn save_video_chip_preference(data_dir: &Path, enabled: bool) -> CaramelResult<()> {
    std::fs::create_dir_all(data_dir)?;
    let (keep, drop) = if enabled {
        (CHIP_ON_FILENAME, CHIP_OFF_FILENAME)
    } else {
        (CHIP_OFF_FILENAME, CHIP_ON_FILENAME)
    };
    let stale = data_dir.join(drop);
    if stale.exists() {
        std::fs::remove_file(&stale)?;
    }
    std::fs::write(
        data_dir.join(keep),
        b"Video chip switch, set from Settings > Playback\n",
    )?;
    set_video_chip_preference(Some(enabled));
    Ok(())
}

/// Why the video chip is not used, when Caramel can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ChipProblem {
    /// Caramel runs in a container that was not given the chip (`/dev/dri` missing).
    ContainerWithoutDevice,
    /// No video chip this build knows how to use on this machine.
    NoChip,
    /// A chip is there (`/dev/dri`) but this build of Caramel cannot use it.
    NotInThisBuild,
    /// A chip is there but its driver refused to encode: see `failures`.
    DriverFailed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoChipInfo {
    /// The way Caramel reaches the chip (`VideoToolbox`, `NVENC`, `VA-API`,
    /// `Media Foundation`), when an encoder opened on it.
    pub backend: Option<&'static str>,
    /// What the chip is, as far as Caramel can tell (`Apple M2 Pro`, `Intel`, `AMD`,
    /// `NVIDIA`).
    pub name: Option<String>,
    /// Video conversions use the chip right now.
    pub in_use: bool,
    /// The chip is used without asking (a backend Caramel tested on a real chip).
    pub on_by_default: bool,
    /// Position of the switch: what conversions will do when the chip is there.
    pub enabled: bool,
    /// `CARAMEL_TRANSCODE_HW` decides: the switch cannot change anything.
    pub set_by_environment: bool,
    /// The switch applies only after Caramel starts again (Synology Intel: another build of
    /// Caramel loads the chip drivers).
    pub applies_after_restart: bool,
    pub problem: Option<ChipProblem>,
    /// `backend: reason` for each way to the chip that did not open.
    pub failures: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessorInfo {
    /// Model name (`Intel(R) Core(TM) i5-12400`), when the system says it.
    pub model: Option<String>,
    /// Threads Caramel may run at once (a container limit included).
    pub threads: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryInfo {
    pub total_bytes: Option<u64>,
    /// Memory free for new work (the container's limit included).
    pub available_bytes: Option<u64>,
    /// What Caramel itself holds in memory.
    pub caramel_bytes: Option<u64>,
    /// Background work (scans, thumbnails, metadata) waits when memory runs low.
    pub guarded: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareInfo {
    pub video_chip: VideoChipInfo,
    pub processor: ProcessorInfo,
    pub memory: MemoryInfo,
}

/// What the machine has, looked at now. Looking for the chip opens a small encoder session
/// the first time (up to a few seconds): call it off the async threads.
#[must_use]
pub fn hardware_info(data_dir: &Path) -> HardwareInfo {
    let report = caramel_streamer::remux::video_transcode::video_chip_report();
    let processor = ProcessorInfo {
        model: processor_model().map(str::to_owned),
        threads: std::thread::available_parallelism().map_or(1, usize::from),
    };
    let video_chip = video_chip_info(
        &report,
        data_dir,
        &Machine::read(),
        processor.model.as_deref(),
    );
    HardwareInfo {
        video_chip,
        processor,
        memory: MemoryInfo {
            total_bytes: total_memory_bytes(),
            available_bytes: caramel_core::load_guard::snapshot().available_bytes,
            caramel_bytes: caramel_memory_bytes(),
            guarded: caramel_core::load_guard::guard_enabled(),
        },
    }
}

/// What the file system says about the chip, apart from what the encoders said.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Machine {
    /// `/dev/dri/renderD*` exists (Linux: an Intel or AMD chip, or an NVIDIA card).
    render_node: bool,
    /// PCI vendor id of that render node (`0x8086`).
    render_vendor: Option<String>,
    /// Caramel runs in Docker, Podman or another container.
    in_container: bool,
    /// A build of Caramel that can load the chip drivers sits beside this one (Synology).
    chip_build_beside: bool,
    /// This build was compiled with a way to reach a chip.
    has_candidates: bool,
}

impl Machine {
    fn read() -> Self {
        let render_node = first_render_node();
        Self {
            render_node: render_node.is_some(),
            render_vendor: render_node.and_then(|node| {
                let path = Path::new("/sys/class/drm").join(node).join("device/vendor");
                std::fs::read_to_string(path)
                    .ok()
                    .map(|v| v.trim().to_owned())
            }),
            in_container: Path::new("/.dockerenv").exists()
                || Path::new("/run/.containerenv").exists(),
            chip_build_beside: chip_build_path().is_some_and(|p| p.is_file()),
            has_candidates: caramel_streamer::remux::video_transcode::video_chip_compiled(),
        }
    }
}

fn first_render_node() -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let mut nodes: Vec<String> = std::fs::read_dir("/dev/dri")
        .ok()?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with("renderD"))
        .collect();
    nodes.sort();
    nodes.into_iter().next()
}

/// `<package>/chip/caramel` when this binary is `<package>/bin/caramel` (Synology).
fn chip_build_path() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.parent()?.join("chip").join("caramel"))
}

fn vendor_name(pci_vendor: &str) -> Option<&'static str> {
    match pci_vendor.to_ascii_lowercase().as_str() {
        "0x8086" => Some("Intel"),
        "0x1002" => Some("AMD"),
        "0x10de" => Some("NVIDIA"),
        _ => None,
    }
}

fn video_chip_info(
    report: &VideoChipReport,
    data_dir: &Path,
    machine: &Machine,
    processor_model: Option<&str>,
) -> VideoChipInfo {
    let set_by_environment = video_chip_set_by_environment();
    // Only the build without a chip way (Synology `bin/caramel`) waits for the other one:
    // when the chip build itself runs and finds nothing, that is a problem to show.
    let applies_after_restart = report.backend.is_none()
        && !machine.has_candidates
        && machine.chip_build_beside
        && machine.render_node;
    let enabled = if applies_after_restart && !set_by_environment {
        // The other build starts only when the switch says so.
        video_chip_preference(data_dir) == Some(true)
    } else {
        match hardware_setting_now() {
            HardwareSetting::Off => false,
            HardwareSetting::On => true,
            HardwareSetting::Auto => report.on_by_default,
        }
    };
    let name = match report.backend {
        Some("VideoToolbox") => processor_model
            .filter(|model| model.starts_with("Apple"))
            .map(str::to_owned),
        Some("NVENC") => Some("NVIDIA".to_owned()),
        _ => machine
            .render_vendor
            .as_deref()
            .and_then(vendor_name)
            .map(str::to_owned),
    };
    VideoChipInfo {
        backend: report.backend,
        name,
        in_use: report.in_use,
        on_by_default: report.on_by_default,
        enabled,
        set_by_environment,
        applies_after_restart,
        problem: chip_problem(report, machine, applies_after_restart),
        failures: report.failures.clone(),
    }
}

fn chip_problem(
    report: &VideoChipReport,
    machine: &Machine,
    applies_after_restart: bool,
) -> Option<ChipProblem> {
    if report.backend.is_some() || applies_after_restart {
        return None;
    }
    if !machine.has_candidates {
        return Some(if machine.render_node {
            ChipProblem::NotInThisBuild
        } else {
            ChipProblem::NoChip
        });
    }
    // An NVIDIA card is reached without /dev/dri (`--gpus all`): its own failure says more.
    if nvidia_failed(&report.failures) {
        return Some(ChipProblem::DriverFailed);
    }
    // Linux builds reach Intel and AMD through /dev/dri; a container must be handed it.
    if cfg!(target_os = "linux") && !machine.render_node {
        return Some(if machine.in_container {
            ChipProblem::ContainerWithoutDevice
        } else {
            ChipProblem::NoChip
        });
    }
    Some(if report.failures.is_empty() {
        ChipProblem::NoChip
    } else {
        ChipProblem::DriverFailed
    })
}

/// NVENC found the NVIDIA driver (`libcuda`) and still failed.
fn nvidia_failed(failures: &[String]) -> bool {
    failures
        .iter()
        .any(|why| why.starts_with("NVENC") && !why.contains("libcuda.so.1 not found"))
}

fn processor_model() -> Option<&'static str> {
    static MODEL: OnceLock<Option<String>> = OnceLock::new();
    MODEL.get_or_init(read_processor_model).as_deref()
}

#[cfg(target_os = "linux")]
fn read_processor_model() -> Option<String> {
    parse_cpuinfo_model(&std::fs::read_to_string("/proc/cpuinfo").ok()?)
}

#[cfg(target_os = "macos")]
fn read_processor_model() -> Option<String> {
    sysctl("machdep.cpu.brand_string")
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn read_processor_model() -> Option<String> {
    None
}

/// `model name` (x86) of a `/proc/cpuinfo` text, spaces tidied.
#[cfg(any(target_os = "linux", test))]
fn parse_cpuinfo_model(cpuinfo: &str) -> Option<String> {
    cpuinfo.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        if key.trim() != "model name" {
            return None;
        }
        let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
        (!value.is_empty()).then_some(value)
    })
}

/// `MemTotal` of a `/proc/meminfo` text, in bytes.
#[cfg(any(target_os = "linux", test))]
fn parse_meminfo_total(meminfo: &str) -> Option<u64> {
    meminfo.lines().find_map(|line| {
        let rest = line.strip_prefix("MemTotal:")?;
        let kib = rest.trim().strip_suffix("kB")?.trim().parse::<u64>().ok()?;
        Some(kib.saturating_mul(1024))
    })
}

#[cfg(target_os = "linux")]
pub(crate) fn total_memory_bytes() -> Option<u64> {
    let host = parse_meminfo_total(&std::fs::read_to_string("/proc/meminfo").ok()?)?;
    // A container limited below the machine sees its own limit.
    let limit = std::fs::read_to_string("/sys/fs/cgroup/memory.max")
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok());
    Some(limit.map_or(host, |limit| limit.min(host)))
}

#[cfg(target_os = "macos")]
pub(crate) fn total_memory_bytes() -> Option<u64> {
    sysctl("hw.memsize")?.parse().ok()
}

#[cfg(target_os = "windows")]
pub(crate) fn total_memory_bytes() -> Option<u64> {
    caramel_hwcodec::memory::total_memory_bytes()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
pub(crate) fn total_memory_bytes() -> Option<u64> {
    None
}

/// Memory Caramel uses right now, in bytes, for the hardware card and Settings › Server
/// (`CAR-365`, one function so both show the same figure). Linux: `VmRSS` of
/// `/proc/self/status`, in kB whatever the page size (`statm` counts pages, and the ARM
/// builds may run on 16K or 64K pages). macOS: the physical footprint, as Activity Monitor
/// shows it. Windows: the working set.
pub(crate) fn caramel_memory_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|status| vm_rss_bytes(&status))
    }
    #[cfg(not(target_os = "linux"))]
    {
        caramel_hwcodec::memory::process_memory_bytes()
    }
}

/// `VmRSS` of a `/proc/<pid>/status` file, in bytes.
#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "read on Linux only, tested everywhere")
)]
fn vm_rss_bytes(status: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    kb.checked_mul(1024)
}

#[cfg(test)]
mod caramel_memory_tests {
    use super::*;

    #[test]
    fn reads_vm_rss_in_kilobytes_whatever_the_page_size() {
        let status = "Name:\tcaramel\nVmPeak:\t  90000 kB\nVmRSS:\t   51200 kB\nThreads:\t9\n";
        assert_eq!(vm_rss_bytes(status), Some(51_200 * 1024));
        assert_eq!(vm_rss_bytes("Name:\tcaramel\n"), None);
    }

    #[test]
    fn this_server_reports_its_memory() {
        if cfg!(any(
            target_os = "linux",
            target_os = "macos",
            target_os = "windows"
        )) {
            assert!(caramel_memory_bytes().is_some_and(|b| b > 0));
        }
    }
}

#[cfg(target_os = "macos")]
fn sysctl(name: &str) -> Option<String> {
    let out = std::process::Command::new("/usr/sbin/sysctl")
        .args(["-n", name])
        .output()
        .ok()?;
    let value = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (out.status.success() && !value.is_empty()).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(backend: Option<&'static str>, failures: &[&str]) -> VideoChipReport {
        VideoChipReport {
            backend,
            on_by_default: backend == Some("VideoToolbox"),
            in_use: backend == Some("VideoToolbox"),
            failures: failures.iter().map(|f| (*f).to_owned()).collect(),
        }
    }

    #[test]
    fn reads_the_processor_model_and_memory() {
        let cpuinfo = "processor\t: 0\nvendor_id\t: GenuineIntel\nmodel name\t: 12th Gen Intel(R)   Core(TM) i5-12400\n";
        assert_eq!(
            parse_cpuinfo_model(cpuinfo).as_deref(),
            Some("12th Gen Intel(R) Core(TM) i5-12400")
        );
        assert_eq!(
            parse_cpuinfo_model("processor : 0\nHardware : Realtek\n"),
            None
        );
        assert_eq!(
            parse_meminfo_total("MemTotal:        1003520 kB\nMemFree: 1 kB\n"),
            Some(1_003_520 * 1024)
        );
    }

    #[test]
    fn names_the_chip_vendor() {
        assert_eq!(vendor_name("0x8086"), Some("Intel"));
        assert_eq!(vendor_name("0x1002"), Some("AMD"));
        assert_eq!(vendor_name("0x10DE"), Some("NVIDIA"));
        assert_eq!(vendor_name("0x1234"), None);
    }

    #[test]
    fn says_why_the_chip_is_not_used() {
        let pc = Machine {
            has_candidates: true,
            ..Machine::default()
        };
        // Docker without --device /dev/dri.
        let docker = Machine {
            in_container: true,
            ..pc.clone()
        };
        if cfg!(target_os = "linux") {
            assert_eq!(
                chip_problem(&report(None, &["VA-API: no render node"]), &docker, false),
                Some(ChipProblem::ContainerWithoutDevice)
            );
        }
        // A chip whose driver refused.
        let with_chip = Machine {
            render_node: true,
            ..pc
        };
        assert_eq!(
            chip_problem(
                &report(None, &["VA-API: driver refused"]),
                &with_chip,
                false
            ),
            Some(ChipProblem::DriverFailed)
        );
        // A build without any way to a chip, on a machine that has one.
        let static_build = Machine {
            render_node: true,
            ..Machine::default()
        };
        assert_eq!(
            chip_problem(&report(None, &[]), &static_build, false),
            Some(ChipProblem::NotInThisBuild)
        );
        assert_eq!(
            chip_problem(&report(None, &[]), &Machine::default(), false),
            Some(ChipProblem::NoChip)
        );
        // Found, or usable after a restart: nothing to explain.
        assert_eq!(
            chip_problem(&report(Some("VA-API"), &[]), &with_chip, false),
            None
        );
        assert_eq!(chip_problem(&report(None, &[]), &static_build, true), None);
    }

    #[test]
    fn the_switch_is_kept_in_the_data_directory() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(video_chip_preference(dir.path()), None);
        save_video_chip_preference(dir.path(), true).unwrap();
        assert_eq!(video_chip_preference(dir.path()), Some(true));
        save_video_chip_preference(dir.path(), false).unwrap();
        assert_eq!(video_chip_preference(dir.path()), Some(false));
        assert!(!dir.path().join(CHIP_ON_FILENAME).exists());
        set_video_chip_preference(None);
    }

    #[test]
    fn a_synology_static_build_offers_the_switch_for_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let synology = Machine {
            render_node: true,
            render_vendor: Some("0x8086".to_owned()),
            chip_build_beside: true,
            ..Machine::default()
        };
        let info = video_chip_info(&report(None, &[]), dir.path(), &synology, None);
        assert!(info.applies_after_restart);
        assert!(!info.enabled);
        assert_eq!(info.problem, None);
        assert_eq!(info.name.as_deref(), Some("Intel"));
        std::fs::write(dir.path().join(CHIP_ON_FILENAME), b"").unwrap();
        let info = video_chip_info(&report(None, &[]), dir.path(), &synology, None);
        assert!(info.enabled);
    }

    #[test]
    fn the_synology_chip_build_shows_its_own_failure() {
        let dir = tempfile::tempdir().unwrap();
        // `<pkg>/chip/caramel` itself runs: the "chip build beside" is this very file.
        let chip_build = Machine {
            render_node: true,
            render_vendor: Some("0x8086".to_owned()),
            chip_build_beside: true,
            has_candidates: true,
            ..Machine::default()
        };
        let info = video_chip_info(
            &report(None, &["VA-API: driver refused"]),
            dir.path(),
            &chip_build,
            None,
        );
        assert!(!info.applies_after_restart);
        assert_eq!(info.problem, Some(ChipProblem::DriverFailed));
    }

    #[test]
    fn an_nvidia_failure_is_not_hidden_behind_dev_dri() {
        let docker = Machine {
            in_container: true,
            has_candidates: true,
            ..Machine::default()
        };
        let nvidia = [
            "NVENC: open session: unsupported device",
            "VA-API: no render node",
        ];
        assert_eq!(
            chip_problem(&report(None, &nvidia), &docker, false),
            Some(ChipProblem::DriverFailed)
        );
        // No NVIDIA driver at all: the missing /dev/dri is still the reason.
        if cfg!(target_os = "linux") {
            let none = [
                "NVENC: driver: libcuda.so.1 not found",
                "VA-API: no render node",
            ];
            assert_eq!(
                chip_problem(&report(None, &none), &docker, false),
                Some(ChipProblem::ContainerWithoutDevice)
            );
        }
    }

    #[test]
    fn a_mac_chip_is_named_after_the_processor() {
        let dir = tempfile::tempdir().unwrap();
        let info = video_chip_info(
            &report(Some("VideoToolbox"), &[]),
            dir.path(),
            &Machine::default(),
            Some("Apple M2 Pro"),
        );
        assert_eq!(info.name.as_deref(), Some("Apple M2 Pro"));
        assert!(info.in_use);
        assert!(info.enabled);
        assert_eq!(info.problem, None);
    }
}
