//! OS-specific bits: elevation, drive listing and the recycle bin.
//! Everything Windows-only lives behind `cfg(windows)` with a portable fallback.

use serde::Serialize;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveInfo {
    pub path: String,
    pub label: String,
    pub kind: DriveKind,
    pub total: Option<u64>,
    pub free: Option<u64>,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    Optical,
    Ram,
    Unknown,
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt, ptr};

    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
        Storage::FileSystem::{
            GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
        UI::{
            Shell::{
                SHEmptyRecycleBinW, SHQueryRecycleBinW, ShellExecuteExW, SEE_MASK_NOASYNC,
                SHELLEXECUTEINFOW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND,
                SHQUERYRBINFO,
            },
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    };

    fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
        s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn is_elevated() -> bool {
        // SAFETY: plain Win32 calls with correctly sized out-params; the token
        // handle is closed on every path after it was opened.
        unsafe {
            let mut token: HANDLE = ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return false;
            }
            let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
            let mut len = 0u32;
            let ok = GetTokenInformation(
                token,
                TokenElevation,
                (&mut elevation as *mut TOKEN_ELEVATION).cast(),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut len,
            );
            CloseHandle(token);
            ok != 0 && elevation.TokenIsElevated != 0
        }
    }

    /// Starts a second, elevated copy of this exe via the "runas" verb (which
    /// shows the UAC prompt). The caller exits on success.
    pub fn relaunch_elevated() -> AppResult<()> {
        let exe = std::env::current_exe()?;
        let verb = wide("runas");
        let file = wide(exe.as_os_str());
        // SAFETY: all string pointers outlive the call; the struct is zeroed and
        // cbSize set as the API requires.
        unsafe {
            let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
            // NOASYNC: we exit right after; without it the launch can be lost.
            info.fMask = SEE_MASK_NOASYNC;
            info.lpVerb = verb.as_ptr();
            info.lpFile = file.as_ptr();
            info.nShow = SW_SHOWNORMAL;
            if ShellExecuteExW(&mut info) == 0 {
                let err = std::io::Error::last_os_error();
                // ERROR_CANCELLED: the user clicked "No" on the UAC prompt.
                return Err(if err.raw_os_error() == Some(1223) {
                    AppError::ElevationFailed("the administrator prompt was declined".into())
                } else {
                    AppError::ElevationFailed(err.to_string())
                });
            }
        }
        Ok(())
    }

    pub fn list_drives() -> Vec<DriveInfo> {
        let mut out = Vec::new();
        // SAFETY: no pointers involved.
        let mask = unsafe { GetLogicalDrives() };
        for i in 0..26u32 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let letter = (b'A' + i as u8) as char;
            let root = format!("{letter}:\\");
            let root_w = wide(&root);
            // SAFETY: root_w is NUL-terminated and lives across all calls below.
            let kind = match unsafe { GetDriveTypeW(root_w.as_ptr()) } {
                2 => DriveKind::Removable,
                3 => DriveKind::Fixed,
                4 => DriveKind::Network,
                5 => DriveKind::Optical,
                6 => DriveKind::Ram,
                _ => DriveKind::Unknown,
            };
            let (mut free, mut total) = (0u64, 0u64);
            // An empty card reader or DVD drive fails here; keep it listed but
            // without sizes rather than hiding it.
            let has_size = unsafe {
                GetDiskFreeSpaceExW(root_w.as_ptr(), ptr::null_mut(), &mut total, &mut free)
            } != 0;
            let mut label_buf = [0u16; 261];
            let has_label = has_size
                && unsafe {
                    GetVolumeInformationW(
                        root_w.as_ptr(),
                        label_buf.as_mut_ptr(),
                        label_buf.len() as u32,
                        ptr::null_mut(),
                        ptr::null_mut(),
                        ptr::null_mut(),
                        ptr::null_mut(),
                        0,
                    )
                } != 0;
            let label = if has_label {
                let n = label_buf.iter().position(|&c| c == 0).unwrap_or(0);
                String::from_utf16_lossy(&label_buf[..n])
            } else {
                String::new()
            };
            out.push(DriveInfo {
                path: root,
                label,
                kind,
                total: has_size.then_some(total),
                free: has_size.then_some(free),
            });
        }
        out
    }

    pub fn recycle_bin_query() -> AppResult<(u64, u64)> {
        // SAFETY: zeroed struct with cbSize set; null root means "all drives".
        unsafe {
            let mut info: SHQUERYRBINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<SHQUERYRBINFO>() as u32;
            let hr = SHQueryRecycleBinW(ptr::null(), &mut info);
            if hr < 0 {
                return Err(AppError::Other(format!(
                    "SHQueryRecycleBin failed (0x{hr:08X})"
                )));
            }
            Ok((info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64))
        }
    }

    pub fn empty_recycle_bin() -> AppResult<()> {
        // SAFETY: null window and root are documented as valid ("all drives").
        let hr = unsafe {
            SHEmptyRecycleBinW(
                ptr::null_mut(),
                ptr::null(),
                SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
            )
        };
        // E_UNEXPECTED is what the shell returns when the bin is already empty.
        const E_UNEXPECTED: i32 = 0x8000_FFFFu32 as i32;
        if hr >= 0 || hr == E_UNEXPECTED {
            Ok(())
        } else {
            Err(AppError::Other(format!(
                "SHEmptyRecycleBin failed (0x{hr:08X})"
            )))
        }
    }
}

#[cfg(windows)]
pub use win::{empty_recycle_bin, is_elevated, list_drives, recycle_bin_query, relaunch_elevated};

#[cfg(not(windows))]
mod portable {
    use super::*;

    pub fn is_elevated() -> bool {
        // Root check without pulling in libc: the effective uid of this process.
        std::fs::metadata("/proc/self")
            .map(|m| {
                use std::os::unix::fs::MetadataExt;
                m.uid() == 0
            })
            .unwrap_or(false)
    }

    pub fn relaunch_elevated() -> AppResult<()> {
        Err(AppError::Unsupported(
            "run the app with sudo to scan protected folders".into(),
        ))
    }

    pub fn list_drives() -> Vec<DriveInfo> {
        let mut out = vec![DriveInfo {
            path: "/".into(),
            label: "Root".into(),
            kind: DriveKind::Fixed,
            total: None,
            free: None,
        }];
        if let Some(home) = std::env::var_os("HOME") {
            out.push(DriveInfo {
                path: home.to_string_lossy().into_owned(),
                label: "Home".into(),
                kind: DriveKind::Fixed,
                total: None,
                free: None,
            });
        }
        out
    }

    pub fn recycle_bin_query() -> AppResult<(u64, u64)> {
        Err(AppError::Unsupported("recycle bin".into()))
    }

    pub fn empty_recycle_bin() -> AppResult<()> {
        Err(AppError::Unsupported("recycle bin".into()))
    }
}

#[cfg(not(windows))]
pub use portable::{
    empty_recycle_bin, is_elevated, list_drives, recycle_bin_query, relaunch_elevated,
};

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn lists_system_drive() {
        let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        assert!(super::list_drives()
            .iter()
            .any(|d| d.path.eq_ignore_ascii_case(&format!("{sys}\\"))));
    }

    #[test]
    fn recycle_bin_is_queryable() {
        assert!(super::recycle_bin_query().is_ok());
    }
}
