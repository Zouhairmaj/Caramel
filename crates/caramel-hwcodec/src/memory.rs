//! Total RAM of the machine on Windows (`CAR-354`). Reading it takes one Win32 call, which is
//! FFI (`unsafe`): it lives here, next to the other Windows FFI, so that caramel-server stays
//! `unsafe`-free. Linux and macOS read it without FFI in caramel-server's `hardware.rs`.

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
