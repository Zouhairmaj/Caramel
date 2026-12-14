//! Memory calls that need `unsafe`, kept here so that caramel-server stays `unsafe`-free:
//!
//! - total RAM of the machine on Windows (`CAR-354`): one Win32 call. Linux and macOS read it
//!   without FFI in caramel-server's `hardware.rs`;
//! - how fast jemalloc hands freed memory back on the static musl builds (`CAR-355`): the
//!   decay keys have no safe wrapper in `tikv-jemalloc-ctl`;
//! - glibc's malloc settings on the glibc Linux builds (`CAR-357`): `mallopt` is a C call;
//! - the memory Caramel itself uses on macOS and Windows (`CAR-365`), shown in Settings: one
//!   system call each. Linux reads `/proc/self/status` in caramel-server.
//!
//! The policy of both allocators lives in caramel-server's `allocator.rs`.

/// Physical memory of the machine in bytes, or `None` when Windows does not answer.
#[cfg(target_os = "windows")]
#[must_use]
pub fn total_memory_bytes() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut status = MEMORYSTATUSEX {
        dwLength: u32::try_from(size_of::<MEMORYSTATUSEX>()).ok()?,
        ..Default::default()
    };
    #[expect(
        unsafe_code,
        reason = "Win32 call writing into a MEMORYSTATUSEX we own, with dwLength set as asked"
    )]
    // SAFETY: `status` is a valid, writable MEMORYSTATUSEX whose `dwLength` holds its size, as
    // GlobalMemoryStatusEx requires; nothing else points to it during the call.
    let answered = unsafe { GlobalMemoryStatusEx(&raw mut status) };
    answered.ok()?;
    (status.ullTotalPhys > 0).then_some(status.ullTotalPhys)
}

/// Physical memory of the machine in bytes: only read on Windows here.
#[cfg(not(target_os = "windows"))]
#[must_use]
pub fn total_memory_bytes() -> Option<u64> {
    None
}

/// Starts jemalloc's background purge thread (one for all arenas) and sets how long freed
/// pages wait before going back to the system, in ms (0: at once). Muzzy pages, a second and
/// lazier stage, are skipped. Static musl builds and the Mac app, where jemalloc is the
/// allocator. jemalloc has no background thread on macOS: there, freed pages go back when
/// the server next allocates, which a running server does all the time.
///
/// # Errors
///
/// A jemalloc control call failed; the settings before it are kept.
#[cfg(any(target_env = "musl", target_os = "macos"))]
pub fn tune_jemalloc(return_delay_ms: isize) -> Result<(), String> {
    use tikv_jemalloc_ctl::{Access, Name};

    let set = |key: &[u8], value: isize| -> Result<(), String> {
        let label = String::from_utf8_lossy(key.strip_suffix(b"\0").unwrap_or(key)).into_owned();
        #[expect(
            unsafe_code,
            reason = "tikv-jemalloc-ctl has no safe wrapper for the decay keys"
        )]
        // SAFETY: every key given is a NUL-terminated jemalloc key whose value is an ssize_t
        // that may be read and written (jemalloc manual, "MALLCTL NAMESPACE"): the
        // `arenas.*_decay_ms` defaults and the `arena.<i>.*_decay_ms` of one arena. `isize` is
        // ssize_t on every target this builds for.
        let name = unsafe { Name::<isize>::new(key) }.map_err(|err| format!("{label}: {err}"))?;
        name.write(value).map_err(|err| format!("{label}: {err}"))
    };
    // Arenas made from now on.
    set(b"arenas.dirty_decay_ms\0", return_delay_ms)?;
    set(b"arenas.muzzy_decay_ms\0", 0)?;
    // Arenas already made at start-up (usually only the first). An index whose arena does
    // not exist yet answers an error and gets the defaults above once made.
    let arenas = tikv_jemalloc_ctl::arenas::narenas::read()
        .map_err(|err| format!("arenas.narenas: {err}"))?;
    for index in 0..arenas {
        let _ = set(
            format!("arena.{index}.dirty_decay_ms\0").as_bytes(),
            return_delay_ms,
        );
        let _ = set(format!("arena.{index}.muzzy_decay_ms\0").as_bytes(), 0);
    }
    start_background_thread()
}

/// One thread purges every arena; jemalloc's default is one per CPU.
#[cfg(target_env = "musl")]
fn start_background_thread() -> Result<(), String> {
    use tikv_jemalloc_ctl::{background_thread, max_background_threads};
    max_background_threads::write(1).map_err(|err| format!("max_background_threads: {err}"))?;
    background_thread::write(true).map_err(|err| format!("background_thread: {err}"))
}

/// jemalloc is built without background threads on macOS.
#[cfg(target_os = "macos")]
#[expect(
    clippy::unnecessary_wraps,
    reason = "same signature as the musl version"
)]
fn start_background_thread() -> Result<(), String> {
    Ok(())
}

/// `mallopt` parameters, from glibc's `malloc.h`.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const M_TRIM_THRESHOLD: std::ffi::c_int = -1;
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const M_ARENA_MAX: std::ffi::c_int = -8;

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[expect(unsafe_code, reason = "declares glibc's mallopt")]
unsafe extern "C" {
    fn mallopt(param: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int;
}

/// Sets glibc's malloc: at most `arena_max` arenas (glibc's default is 8 per core, each
/// holding its own freed memory) and the free space at the top of the heap above which it
/// goes back to the system, in bytes. `None` leaves a setting alone. Glibc Linux builds only.
///
/// Setting the trim threshold also stops glibc from raising its `mmap` threshold on its own:
/// large buffers (HLS pieces) then keep their own mapping and go back to the system when
/// freed.
///
/// # Errors
///
/// glibc refused a setting; the ones before it are kept.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn tune_glibc_malloc(
    arena_max: Option<std::ffi::c_int>,
    trim_threshold: Option<std::ffi::c_int>,
) -> Result<(), String> {
    let set = |param: std::ffi::c_int, value: std::ffi::c_int, label: &str| {
        #[expect(unsafe_code, reason = "C call into glibc with two integers")]
        // SAFETY: mallopt takes two ints by value and touches only glibc's own malloc state,
        // under its own lock; any value is accepted or refused with 0.
        let done = unsafe { mallopt(param, value) };
        if done == 1 {
            Ok(())
        } else {
            Err(format!("mallopt {label} = {value} refused"))
        }
    };
    if let Some(value) = arena_max {
        set(M_ARENA_MAX, value, "M_ARENA_MAX")?;
    }
    if let Some(value) = trim_threshold {
        set(M_TRIM_THRESHOLD, value, "M_TRIM_THRESHOLD")?;
    }
    Ok(())
}

/// `RUSAGE_INFO_V2` of `<sys/resource.h>`, as far as `ri_phys_footprint`.
#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Default)]
struct RusageInfoV2 {
    ri_uuid: [u8; 16],
    ri_user_time: u64,
    ri_system_time: u64,
    ri_pkg_idle_wkups: u64,
    ri_interrupt_wkups: u64,
    ri_pageins: u64,
    ri_wired_size: u64,
    ri_resident_size: u64,
    ri_phys_footprint: u64,
    ri_proc_start_abstime: u64,
    ri_proc_exit_abstime: u64,
    ri_child_user_time: u64,
    ri_child_system_time: u64,
    ri_child_pkg_idle_wkups: u64,
    ri_child_interrupt_wkups: u64,
    ri_child_pageins: u64,
    ri_child_elapsed_abstime: u64,
    ri_diskio_bytesread: u64,
    ri_diskio_byteswritten: u64,
}

#[cfg(target_os = "macos")]
const RUSAGE_INFO_V2: std::ffi::c_int = 2;

#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "declares libproc's proc_pid_rusage")]
unsafe extern "C" {
    fn proc_pid_rusage(
        pid: std::ffi::c_int,
        flavor: std::ffi::c_int,
        buffer: *mut RusageInfoV2,
    ) -> std::ffi::c_int;
}

/// Memory this process uses, in bytes: its physical footprint, the "Memory" column of
/// Activity Monitor. `None` when macOS does not answer.
#[cfg(target_os = "macos")]
#[must_use]
pub fn process_memory_bytes() -> Option<u64> {
    let mut info = RusageInfoV2::default();
    let pid = std::ffi::c_int::try_from(std::process::id()).ok()?;
    #[expect(
        unsafe_code,
        reason = "libproc call writing into a rusage_info_v2 we own"
    )]
    // SAFETY: `info` is a writable, properly aligned struct with the layout of
    // `rusage_info_v2`, the flavor asked for; the call writes at most that many bytes.
    let answered = unsafe { proc_pid_rusage(pid, RUSAGE_INFO_V2, &raw mut info) };
    (answered == 0 && info.ri_phys_footprint > 0).then_some(info.ri_phys_footprint)
}

/// Memory this process uses, in bytes: its working set, the "Memory" Task Manager shows
/// in its details. `None` when Windows does not answer.
#[cfg(target_os = "windows")]
#[must_use]
pub fn process_memory_bytes() -> Option<u64> {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;

    let size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS>()).ok()?;
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size,
        ..Default::default()
    };
    #[expect(
        unsafe_code,
        reason = "Win32 call writing into a PROCESS_MEMORY_COUNTERS we own, with cb set"
    )]
    // SAFETY: the pseudo-handle of the current process is always valid; `counters` is a
    // writable PROCESS_MEMORY_COUNTERS whose `cb` and the size passed hold its size.
    let answered = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &raw mut counters, size) };
    answered.ok()?;
    u64::try_from(counters.WorkingSetSize)
        .ok()
        .filter(|b| *b > 0)
}

/// Read without FFI elsewhere (Linux: caramel-server reads `/proc/self/status`).
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[must_use]
pub fn process_memory_bytes() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "windows")]
    #[test]
    fn windows_reports_some_ram() {
        let bytes = super::total_memory_bytes().expect("Windows answers");
        assert!(bytes >= 512 * 1024 * 1024, "{bytes}");
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[test]
    fn this_process_uses_some_memory() {
        let bytes = super::process_memory_bytes().expect("the system answers");
        // A test binary holds at least a megabyte and far less than 4 GB.
        assert!((1024 * 1024..4 << 30).contains(&bytes), "{bytes}");
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn other_systems_read_the_ram_elsewhere() {
        assert_eq!(super::total_memory_bytes(), None);
    }
}
