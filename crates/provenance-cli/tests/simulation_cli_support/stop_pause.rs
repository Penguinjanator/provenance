//! The pause of a stopped write at the rename of its live state, on Windows.
//!
//! A write of two keys or more writes the marker, and then renames the live
//! state directory into its transaction and installs the new state. On
//! Windows the store syncs no directory (`durability::sync_directory`), so
//! only a few file operations come between the marker and the install, and
//! a look at the disk can see the marker after the install. The pause holds
//! a read and handle oplock on the live state directory. The rename of that
//! directory breaks the oplock and waits until the test releases it. So the
//! test sees the marker and kills the write before the install, at each
//! run. The copy of the state before the marker only reads the directory,
//! and a read breaks no oplock. Other systems have no such wait: there, the
//! syncs of the directories between the marker and the install give the
//! look its time.
//!
//! On Windows the pause holds the write at the point of the prepared marker,
//! so a stop after the marker on Windows covers only that point and not the
//! later point where the write moves the live state away.

use std::path::Path;

#[cfg(windows)]
pub use held::Pause;

/// On this system no pause holds a write.
#[cfg(not(windows))]
pub type Pause = std::convert::Infallible;

/// Holds the pause on `directory`, or gives `None` when the directory does
/// not exist.
#[cfg(windows)]
pub fn hold(directory: &Path) -> Option<Pause> {
    Pause::hold(directory)
}

/// Gives no pause: this system has no oplock.
#[cfg(not(windows))]
pub const fn hold(_directory: &Path) -> Option<Pause> {
    None
}

/// Tells if another process broke the oplock of `pause`, when there is a
/// pause. The operation of that process then waits until the pause drops.
#[cfg(windows)]
pub fn broke(pause: Option<&Pause>) -> bool {
    pause.is_some_and(Pause::broke)
}

/// No pause exists on this system, so none broke.
#[cfg(not(windows))]
pub const fn broke(_pause: Option<&Pause>) -> bool {
    false
}

#[cfg(windows)]
mod held {
    use std::os::windows::ffi::OsStrExt as _;
    use std::path::Path;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, GENERIC_READ, HANDLE,
        INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Ioctl::{
        FSCTL_REQUEST_OPLOCK, OPLOCK_LEVEL_CACHE_HANDLE, OPLOCK_LEVEL_CACHE_READ,
        REQUEST_OPLOCK_CURRENT_VERSION, REQUEST_OPLOCK_INPUT_BUFFER,
        REQUEST_OPLOCK_INPUT_FLAG_REQUEST, REQUEST_OPLOCK_OUTPUT_BUFFER,
    };
    use windows_sys::Win32::System::IO::{
        CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED,
    };

    /// The version of the oplock structures.
    fn version() -> u16 {
        u16::try_from(REQUEST_OPLOCK_CURRENT_VERSION).expect("the oplock version is small")
    }

    /// The size of `T`, for a field or an argument of the request.
    fn size<T, N: TryFrom<usize>>() -> N {
        N::try_from(size_of::<T>())
            .ok()
            .expect("an oplock structure is small")
    }

    /// A read and handle oplock on one directory. A rename of the directory
    /// by another process waits until the pause drops.
    pub struct Pause {
        handle: HANDLE,
        /// The system writes these two when the oplock breaks, so they stay
        /// at one address until the request ends.
        overlapped: Box<OVERLAPPED>,
        output: Box<REQUEST_OPLOCK_OUTPUT_BUFFER>,
    }

    impl Pause {
        /// Holds the oplock on `directory`, or gives `None` when the
        /// directory does not exist. A refused oplock fails the test.
        pub fn hold(directory: &Path) -> Option<Self> {
            let name: Vec<u16> = directory
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            // SAFETY: `name` ends with a zero, and the other arguments are
            // constants or null.
            let handle = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ,
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                    0,
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                return None;
            }
            let input = REQUEST_OPLOCK_INPUT_BUFFER {
                StructureVersion: version(),
                StructureLength: size::<REQUEST_OPLOCK_INPUT_BUFFER, _>(),
                RequestedOplockLevel: OPLOCK_LEVEL_CACHE_READ | OPLOCK_LEVEL_CACHE_HANDLE,
                Flags: REQUEST_OPLOCK_INPUT_FLAG_REQUEST,
            };
            // SAFETY: both are plain C structures, for which zero is valid.
            let mut pause = Self {
                handle,
                overlapped: Box::new(unsafe { std::mem::zeroed() }),
                output: Box::new(unsafe { std::mem::zeroed() }),
            };
            pause.output.StructureVersion = version();
            pause.output.StructureLength = size::<REQUEST_OPLOCK_OUTPUT_BUFFER, _>();
            // SAFETY: the handle is open for overlapped I/O, and the
            // output and the overlapped structure live in `pause` until the
            // request ends in `drop`.
            let done = unsafe {
                DeviceIoControl(
                    handle,
                    FSCTL_REQUEST_OPLOCK,
                    std::ptr::from_ref(&input).cast(),
                    size::<REQUEST_OPLOCK_INPUT_BUFFER, _>(),
                    std::ptr::from_mut(&mut *pause.output).cast(),
                    size::<REQUEST_OPLOCK_OUTPUT_BUFFER, _>(),
                    std::ptr::null_mut(),
                    &mut *pause.overlapped,
                )
            };
            // SAFETY: no call comes between the request and this one.
            let error = unsafe { GetLastError() };
            assert!(
                done == 0 && error == ERROR_IO_PENDING,
                "the system refused the oplock of {}: error {error}",
                directory.display()
            );
            Some(pause)
        }

        /// Tells if another process broke the oplock. Its operation then
        /// waits until the pause drops.
        pub fn broke(&self) -> bool {
            let mut bytes = 0;
            // SAFETY: the overlapped structure is the one of the request.
            let done =
                unsafe { GetOverlappedResult(self.handle, &*self.overlapped, &mut bytes, 0) };
            // SAFETY: no call comes between the check and this one.
            done != 0 || unsafe { GetLastError() } != ERROR_IO_INCOMPLETE
        }
    }

    impl Drop for Pause {
        /// Ends the request, and closes the handle, which releases the
        /// oplock and lets a waiting operation go on.
        fn drop(&mut self) {
            let mut bytes = 0;
            // SAFETY: the handle and the overlapped structure are those of
            // the request; the wait ends when the cancel ends the request.
            unsafe {
                if !self.broke() {
                    CancelIoEx(self.handle, &*self.overlapped);
                }
                GetOverlappedResult(self.handle, &*self.overlapped, &mut bytes, 1);
                CloseHandle(self.handle);
            }
        }
    }
}
