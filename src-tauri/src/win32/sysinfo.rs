//! Machine size, read locally to suggest a model that fits. Never logged or sent anywhere.
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// Total physical memory in bytes (0 if Windows will not say).
pub fn total_ram_bytes() -> u64 {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `m` is a properly sized MEMORYSTATUSEX with dwLength set, as the API requires.
    match unsafe { GlobalMemoryStatusEx(&mut m) } {
        Ok(()) => m.ullTotalPhys,
        Err(_) => 0,
    }
}
