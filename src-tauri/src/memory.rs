//! RAM status and clearing.
//!
//! "Clearing" never discards data a program still needs. Each area asks Windows
//! to give pages back early: they are re-read (or faulted back in) on demand.
//! Everything except working-set trimming needs administrator rights.

use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

/// Declaration order is execution order: trimmed pages land on the modified and
/// standby lists, so those are flushed and purged afterwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MemoryArea {
    /// Trim the private working set of every process we may open.
    WorkingSets,
    /// Release the system file cache.
    SystemCache,
    /// Write modified pages to disk so they can be reused.
    ModifiedList,
    /// Drop cached pages kept on the standby list.
    StandbyList,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryStatus {
    pub total: u64,
    /// Free plus standby: what a new allocation can get right now.
    pub available: u64,
    pub cached: u64,
    pub committed: u64,
    pub commit_limit: u64,
    pub processes: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AreaOutcome {
    pub area: MemoryArea,
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryClearReport {
    pub before: MemoryStatus,
    pub after: MemoryStatus,
    pub outcomes: Vec<AreaOutcome>,
    pub elapsed_ms: u64,
}

/// Runs each requested area once. A failing area is reported in its outcome and
/// does not stop the others.
pub fn clear(areas: &[MemoryArea]) -> AppResult<MemoryClearReport> {
    let mut areas = areas.to_vec();
    areas.sort_unstable();
    areas.dedup();
    if areas.is_empty() {
        return Err(AppError::Other("nothing selected to clear".into()));
    }

    let started = Instant::now();
    let before = status()?;
    let outcomes = areas
        .into_iter()
        .map(|area| match run(area) {
            Ok(message) => AreaOutcome {
                area,
                ok: true,
                message,
            },
            Err(e) => AreaOutcome {
                area,
                ok: false,
                message: e.to_string(),
            },
        })
        .collect();

    Ok(MemoryClearReport {
        before,
        after: status()?,
        outcomes,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

#[cfg(windows)]
mod win {
    use std::{ffi::c_void, io, ptr};

    use windows_sys::Win32::{
        Foundation::{CloseHandle, GetLastError, ERROR_NOT_ALL_ASSIGNED, HANDLE},
        Security::{
            AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES,
            SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
        },
        System::{
            Memory::SetSystemFileCacheSize,
            ProcessStatus::{
                K32EmptyWorkingSet, K32EnumProcesses, K32GetPerformanceInfo,
                PERFORMANCE_INFORMATION,
            },
            Threading::{
                GetCurrentProcess, OpenProcess, OpenProcessToken,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
            },
        },
    };

    use super::*;

    // Not part of the documented Win32 surface, so declared here. The class and
    // commands are the ones Sysinternals RAMMap uses.
    #[link(name = "ntdll")]
    extern "system" {
        fn NtSetSystemInformation(class: i32, info: *const c_void, length: u32) -> i32;
    }
    const SYSTEM_MEMORY_LIST_INFORMATION: i32 = 80;
    const MEMORY_FLUSH_MODIFIED_LIST: u32 = 3;
    const MEMORY_PURGE_STANDBY_LIST: u32 = 4;

    pub fn status() -> AppResult<MemoryStatus> {
        // SAFETY: zeroed out-struct with its size passed as the API requires.
        let info = unsafe {
            let mut info: PERFORMANCE_INFORMATION = std::mem::zeroed();
            let size = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
            if K32GetPerformanceInfo(&mut info, size) == 0 {
                return Err(io::Error::last_os_error().into());
            }
            info
        };
        let bytes = |pages: usize| pages as u64 * info.PageSize as u64;
        Ok(MemoryStatus {
            total: bytes(info.PhysicalTotal),
            available: bytes(info.PhysicalAvailable),
            cached: bytes(info.SystemCache),
            committed: bytes(info.CommitTotal),
            commit_limit: bytes(info.CommitLimit),
            processes: info.ProcessCount,
        })
    }

    pub fn run(area: MemoryArea) -> AppResult<String> {
        match area {
            MemoryArea::WorkingSets => trim_working_sets(),
            MemoryArea::SystemCache => {
                enable_privilege("SeIncreaseQuotaPrivilege")?;
                // SAFETY: no pointers. (-1, -1) is the documented "flush" request.
                if unsafe { SetSystemFileCacheSize(usize::MAX, usize::MAX, 0) } == 0 {
                    return Err(io::Error::last_os_error().into());
                }
                Ok("system file cache released".into())
            }
            MemoryArea::ModifiedList => {
                memory_list_command(MEMORY_FLUSH_MODIFIED_LIST)?;
                Ok("modified pages written to disk".into())
            }
            MemoryArea::StandbyList => {
                memory_list_command(MEMORY_PURGE_STANDBY_LIST)?;
                Ok("standby list purged".into())
            }
        }
    }

    fn process_ids() -> AppResult<Vec<u32>> {
        let mut ids = vec![0u32; 1024];
        loop {
            let size = (ids.len() * std::mem::size_of::<u32>()) as u32;
            let mut used = 0u32;
            // SAFETY: the buffer is exactly `size` bytes long.
            if unsafe { K32EnumProcesses(ids.as_mut_ptr(), size, &mut used) } == 0 {
                return Err(io::Error::last_os_error().into());
            }
            // A completely filled buffer may mean the list was cut off.
            if used < size {
                ids.truncate(used as usize / std::mem::size_of::<u32>());
                return Ok(ids);
            }
            ids.resize(ids.len() * 2, 0);
        }
    }

    pub(super) fn trim_process(pid: u32) -> bool {
        // SAFETY: the handle is checked for null and closed after use.
        unsafe {
            let process = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA,
                0,
                pid,
            );
            if process.is_null() {
                return false;
            }
            let ok = K32EmptyWorkingSet(process) != 0;
            CloseHandle(process);
            ok
        }
    }

    fn trim_working_sets() -> AppResult<String> {
        // PID 0 is the idle pseudo-process; it has nothing to trim.
        let ids: Vec<u32> = process_ids()?.into_iter().filter(|&p| p != 0).collect();
        let trimmed = ids.iter().filter(|&&p| trim_process(p)).count();
        let skipped = ids.len() - trimmed;
        Ok(if skipped == 0 {
            format!("trimmed {trimmed} processes")
        } else {
            format!("trimmed {trimmed} processes, {skipped} protected ones skipped")
        })
    }

    /// Turns on a privilege the token already holds (administrators only for the
    /// ones used here).
    fn enable_privilege(name: &str) -> AppResult<()> {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `wide` is NUL-terminated and outlives the lookup; the token is
        // closed on every path after it was opened.
        unsafe {
            let mut token: HANDLE = ptr::null_mut();
            if OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
                &mut token,
            ) == 0
            {
                return Err(io::Error::last_os_error().into());
            }
            let mut privileges = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: std::mem::zeroed(),
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            // AdjustTokenPrivileges "succeeds" even when the privilege is not
            // held; only the last error tells.
            let enabled =
                LookupPrivilegeValueW(ptr::null(), wide.as_ptr(), &mut privileges.Privileges[0].Luid)
                    != 0
                    && AdjustTokenPrivileges(
                        token,
                        0,
                        &privileges,
                        0,
                        ptr::null_mut(),
                        ptr::null_mut(),
                    ) != 0
                    && GetLastError() != ERROR_NOT_ALL_ASSIGNED;
            CloseHandle(token);
            if enabled {
                Ok(())
            } else {
                Err(AppError::NeedsElevation(
                    "restart the app as administrator".into(),
                ))
            }
        }
    }

    fn memory_list_command(command: u32) -> AppResult<()> {
        enable_privilege("SeProfileSingleProcessPrivilege")?;
        // SAFETY: the class expects a 4-byte command; `command` outlives the call.
        let status = unsafe {
            NtSetSystemInformation(
                SYSTEM_MEMORY_LIST_INFORMATION,
                (&command as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            )
        };
        if status < 0 {
            return Err(AppError::Other(format!(
                "Windows refused the request (NTSTATUS 0x{status:08X})"
            )));
        }
        Ok(())
    }
}

#[cfg(windows)]
use win::run;
#[cfg(windows)]
pub use win::status;

#[cfg(not(windows))]
pub fn status() -> AppResult<MemoryStatus> {
    Err(AppError::Unsupported("memory status".into()))
}

#[cfg(not(windows))]
fn run(_area: MemoryArea) -> AppResult<String> {
    Err(AppError::Unsupported("memory clearing".into()))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn status_is_plausible() {
        let s = status().expect("status");
        assert!(s.total > 0);
        assert!(s.available <= s.total);
        assert!(s.committed <= s.commit_limit);
        assert!(s.processes > 0);
    }

    #[test]
    fn empty_request_is_rejected() {
        assert!(clear(&[]).is_err());
    }

    #[test]
    fn trims_own_process() {
        assert!(win::trim_process(std::process::id()));
    }

    #[test]
    fn privileged_areas_fail_without_elevation() {
        // Elevated runs would really purge the machine's caches; skip there.
        if crate::platform::is_elevated() {
            return;
        }
        let report = clear(&[
            MemoryArea::StandbyList,
            MemoryArea::SystemCache,
            MemoryArea::StandbyList,
        ])
        .expect("report");
        let areas: Vec<_> = report.outcomes.iter().map(|o| o.area).collect();
        assert_eq!(areas, [MemoryArea::SystemCache, MemoryArea::StandbyList]);
        assert!(report.outcomes.iter().all(|o| !o.ok));
    }

    /// Touches every process on the machine, so it only runs on request:
    /// `cargo test trims_all -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn trims_all_working_sets() {
        let report = clear(&[MemoryArea::WorkingSets]).expect("report");
        println!(
            "{} | available {} -> {} MB in {} ms",
            report.outcomes[0].message,
            report.before.available >> 20,
            report.after.available >> 20,
            report.elapsed_ms
        );
        assert!(report.outcomes[0].ok);
    }
}
