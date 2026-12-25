//! File-system details that differ per platform.

use std::fs::File;

/// Tell NTFS the file is sparse *before* it is sized.
///
/// Without this, the first write near the end of a freshly sized multi-gigabyte file makes
/// Windows zero-fill everything in front of it, which stalls the download for seconds on an
/// SSD and far longer on a hard disk. With it, every connection can start writing at its own
/// offset immediately. Failure is harmless (FAT/exFAT volumes simply do not support it).
#[cfg(windows)]
pub fn mark_sparse(file: &File) {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::ptr::null_mut;

    #[link(name = "kernel32")]
    extern "system" {
        fn DeviceIoControl(
            device: *mut c_void,
            control_code: u32,
            in_buffer: *mut c_void,
            in_buffer_size: u32,
            out_buffer: *mut c_void,
            out_buffer_size: u32,
            bytes_returned: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
    }
    const FSCTL_SET_SPARSE: u32 = 0x0009_00C4;

    let mut returned: u32 = 0;
    // SAFETY: the handle is valid for the lifetime of `file`; FSCTL_SET_SPARSE with no input
    // buffer takes no pointers other than `returned`, which outlives the call.
    unsafe {
        DeviceIoControl(
            file.as_raw_handle() as *mut c_void,
            FSCTL_SET_SPARSE,
            null_mut(),
            0,
            null_mut(),
            0,
            &mut returned,
            null_mut(),
        );
    }
}

#[cfg(not(windows))]
pub fn mark_sparse(_file: &File) {
    // Files on ext4, APFS, XFS, btrfs… are sparse by default.
}

/// Rename with a few retries: on Windows an antivirus scanner often holds a freshly written
/// file open for a moment.
pub fn rename_patiently(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    let mut last = None;
    for attempt in 0..12 {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(100 + attempt * 50));
            }
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("rename failed")))
}
