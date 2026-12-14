//! Memory calls that need `unsafe`, kept here so that caramel-server stays `unsafe`-free:
//!
//! - total RAM of the machine on Windows (`CAR-354`): one Win32 call. Linux and macOS read it
//!   without FFI in caramel-server's `hardware.rs`;
//! - how fast jemalloc hands freed memory back on the static musl builds (`CAR-355`): the
//!   decay keys have no safe wrapper in `tikv-jemalloc-ctl`;
//! - glibc's malloc settings on the glibc Linux builds (`CAR-357`): `mallopt` is a C call.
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
/// lazier stage, are skipped. Static musl builds only, where jemalloc is the allocator.
///
/// # Errors
///
/// A jemalloc control call failed; the settings before it are kept.
#[cfg(target_env = "musl")]
pub fn tune_jemalloc(return_delay_ms: isize) -> Result<(), String> {
    use tikv_jemalloc_ctl::{Access, Name, background_thread, max_background_threads};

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
    // One thread purges every arena; jemalloc's default is one per CPU.
    max_background_threads::write(1).map_err(|err| format!("max_background_threads: {err}"))?;
    background_thread::write(true).map_err(|err| format!("background_thread: {err}"))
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

#[cfg(test)]
mod tests {
    #[cfg(target_os = "windows")]
    #[test]
    fn windows_reports_some_ram() {
        let bytes = super::total_memory_bytes().expect("Windows answers");
        assert!(bytes >= 512 * 1024 * 1024, "{bytes}");
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn other_systems_read_the_ram_elsewhere() {
        assert_eq!(super::total_memory_bytes(), None);
    }
}
