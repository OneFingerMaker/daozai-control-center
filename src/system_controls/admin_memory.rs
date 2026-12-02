//! One-shot elevated helper. Only fixed cleanup operations are accepted; results travel
//! in the process exit code, with no elevated file writes, scripts, or IPC endpoints.
use std::ffi::OsString;

const FLAG: &str = "--daozai-memory-cleanup";
const RESULT: u32 = 0xDA01_0000;
const REJECTED: u32 = 0xDA02_FFFF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    Cache,
    Standby,
    Both,
}
impl Selection {
    fn argument(self) -> &'static str {
        match self {
            Self::Cache => "cache",
            Self::Standby => "standby",
            Self::Both => "both",
        }
    }
    fn includes(self, operation: Self) -> bool {
        self == Self::Both || self == operation
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Outcome {
    Skipped = 0,
    Success = 1,
    Privilege = 2,
    Unsupported = 3,
    Denied = 4,
    Failed = 5,
    NotElevated = 6,
}
impl Outcome {
    fn decode(value: u32) -> Option<Self> {
        Some(match value {
            0 => Self::Skipped,
            1 => Self::Success,
            2 => Self::Privilege,
            3 => Self::Unsupported,
            4 => Self::Denied,
            5 => Self::Failed,
            6 => Self::NotElevated,
            _ => return None,
        })
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Skipped => crate::tr!("未执行", "Not requested"),
            Self::Success => crate::tr!("已完成", "Completed"),
            Self::Privilege => crate::tr!("缺少所需系统特权", "Required privilege unavailable"),
            Self::Unsupported => crate::tr!("系统不支持此操作", "Unsupported by this system"),
            Self::Denied => crate::tr!("系统拒绝访问", "Access denied"),
            Self::Failed => crate::tr!("清理失败", "Cleanup failed"),
            Self::NotElevated => crate::tr!("未获得管理员权限", "Not elevated"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub cache: Outcome,
    pub standby: Outcome,
    pub available_before: Option<u64>,
    pub available_after: Option<u64>,
}
impl Report {
    fn encode(&self) -> u32 {
        RESULT | (self.cache as u32) << 4 | self.standby as u32
    }
    fn decode(code: u32, selection: Selection) -> Result<Self, String> {
        let invalid = || {
            crate::tr!(
                "管理员清理程序未返回有效结果，请重试",
                "The elevated helper did not return a valid result. Retry."
            )
            .to_owned()
        };
        if code & !0xFF != RESULT {
            return Err(invalid());
        }
        let cache = Outcome::decode((code >> 4) & 0xF).ok_or_else(invalid)?;
        let standby = Outcome::decode(code & 0xF).ok_or_else(invalid)?;
        if selection.includes(Selection::Cache) == (cache == Outcome::Skipped)
            || selection.includes(Selection::Standby) == (standby == Outcome::Skipped)
        {
            return Err(invalid());
        }
        Ok(Self {
            cache,
            standby,
            available_before: None,
            available_after: None,
        })
    }
}

fn selected(selection: Selection, mut clean: impl FnMut(Selection) -> Outcome) -> Report {
    // A failed cache cleanup does not suppress the separately requested standby cleanup.
    let mut run = |operation| {
        if selection.includes(operation) {
            clean(operation)
        } else {
            Outcome::Skipped
        }
    };
    Report {
        cache: run(Selection::Cache),
        standby: run(Selection::Standby),
        available_before: None,
        available_after: None,
    }
}

fn request(arguments: &[OsString]) -> Option<Result<Selection, ()>> {
    if arguments.first().is_none_or(|a| a != FLAG) {
        return None;
    }
    Some(match arguments.get(1).and_then(|a| a.to_str()) {
        Some("cache") if arguments.len() == 2 => Ok(Selection::Cache),
        Some("standby") if arguments.len() == 2 => Ok(Selection::Standby),
        Some("both") if arguments.len() == 2 => Ok(Selection::Both),
        _ => Err(()),
    })
}

/// Call before loading settings, plugins, diagnostics, single-instance checks, or GUI.
/// Windows preserves all 32 exit-code bits via process::exit, unlike ExitCode::from(u8).
pub fn command(arguments: impl IntoIterator<Item = OsString>) -> Option<u32> {
    let arguments: Vec<_> = arguments.into_iter().collect();
    let selection = match request(&arguments)? {
        Ok(selection) => selection,
        Err(()) => return Some(REJECTED),
    };
    #[cfg(windows)]
    return Some(native::clean(selection).encode());
    #[cfg(not(windows))]
    Some(selected(selection, |_| Outcome::Unsupported).encode())
}

fn launch_error(code: u32) -> String {
    if code == 1223 {
        crate::tr!(
            "已取消管理员授权，未执行系统清理",
            "Administrator approval cancelled; no system cleanup performed"
        )
        .into()
    } else {
        format!(
            "{} ({code})",
            crate::tr!(
                "无法启动管理员清理程序",
                "Could not start the elevated helper"
            )
        )
    }
}

#[cfg(windows)]
pub fn run(selection: Selection) -> Result<Report, String> {
    native::run(selection)
}

#[cfg(windows)]
mod native {
    use super::*;
    use crate::system_controls::win::Handle;
    use std::{mem::size_of, os::windows::ffi::OsStrExt};
    use windows::{
        core::{w, PCWSTR},
        Win32::{
            Foundation::{GetLastError, SetLastError, ERROR_SUCCESS, HANDLE, LUID, WAIT_OBJECT_0},
            Security::*,
            System::{Com::*, Memory::SetSystemFileCacheSize, SystemInformation::*, Threading::*},
            UI::{Shell::*, WindowsAndMessaging::SW_HIDE},
        },
    };

    // Native ABI, independently declared from phnt's SYSTEM_INFORMATION_CLASS and
    // SYSTEM_MEMORY_LIST_COMMAND: class 80, MemoryPurgeStandbyList = 4 (Vista+).
    // No modified-page flush, all-process trimming, or persistent quota changes.
    #[link(name = "ntdll")]
    extern "system" {
        fn NtSetSystemInformation(class: i32, information: *const u32, length: u32) -> i32;
    }

    struct Privilege {
        token: Handle,
        previous: TOKEN_PRIVILEGES,
    }
    impl Privilege {
        unsafe fn enable(name: PCWSTR) -> Result<Self, Outcome> {
            let mut token = HANDLE::default();
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY | TOKEN_ADJUST_PRIVILEGES,
                &mut token,
            )
            .map_err(|_| Outcome::Privilege)?;
            let token = Handle(token);
            let mut luid = LUID::default();
            LookupPrivilegeValueW(None, name, &mut luid).map_err(|_| Outcome::Privilege)?;
            let state = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            let mut guard = Self {
                token,
                previous: TOKEN_PRIVILEGES::default(),
            };
            let mut returned = 0;
            SetLastError(ERROR_SUCCESS);
            let adjusted = AdjustTokenPrivileges(
                guard.token.0,
                false,
                Some(&state),
                size_of::<TOKEN_PRIVILEGES>() as u32,
                Some(&mut guard.previous),
                Some(&mut returned),
            );
            let error = GetLastError(); // BOOL success alone does not mean all privileges were assigned.
            if adjusted.is_err() || error != ERROR_SUCCESS {
                return Err(Outcome::Privilege);
            }
            Ok(guard)
        }
    }
    impl Drop for Privilege {
        fn drop(&mut self) {
            unsafe {
                if self.previous.PrivilegeCount != 0 {
                    let _ = AdjustTokenPrivileges(
                        self.token.0,
                        false,
                        Some(&self.previous),
                        0,
                        None,
                        None,
                    );
                }
            }
        }
    }
    unsafe fn elevated() -> bool {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let token = Handle(token);
        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = 0;
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
        .is_ok()
            && elevation.TokenIsElevated != 0
    }
    pub(super) fn clean(selection: Selection) -> Report {
        unsafe {
            if !elevated() {
                return selected(selection, |_| Outcome::NotElevated);
            }
            selected(selection, |operation| {
                let name = if operation == Selection::Cache {
                    SE_INCREASE_QUOTA_NAME
                } else {
                    SE_PROF_SINGLE_PROCESS_NAME
                };
                let _privilege = match Privilege::enable(name) {
                    Ok(p) => p,
                    Err(e) => return e,
                };
                if operation == Selection::Cache {
                    // SIZE_T(-1), SIZE_T(-1), flags=0 flushes the cache working set;
                    // existing hard/soft cache limits are retained.
                    match SetSystemFileCacheSize(usize::MAX, usize::MAX, 0) {
                        Ok(()) => Outcome::Success,
                        Err(e) => match e.code().0 as u32 & 0xFFFF {
                            5 => Outcome::Denied,
                            1314 => Outcome::Privilege,
                            1 | 50 | 120 => Outcome::Unsupported,
                            _ => Outcome::Failed,
                        },
                    }
                } else {
                    let command = 4u32;
                    match NtSetSystemInformation(80, &command, size_of::<u32>() as u32) as u32 {
                        0..=0x7FFF_FFFF => Outcome::Success,
                        0xC000_0061 => Outcome::Privilege,
                        0xC000_0022 => Outcome::Denied,
                        0xC000_0002 | 0xC000_0003 | 0xC000_00BB => Outcome::Unsupported,
                        _ => Outcome::Failed,
                    }
                }
            })
        }
    }
    fn available() -> Option<u64> {
        let mut status = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        unsafe {
            GlobalMemoryStatusEx(&mut status).ok()?;
        }
        Some(status.ullAvailPhys)
    }
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }
    pub(super) fn run(selection: Selection) -> Result<Report, String> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
                .ok()
                .map_err(|e| e.to_string())?;
            let _com = Com;
            let path: Vec<u16> = std::env::current_exe()
                .map_err(|e| e.to_string())?
                .as_os_str()
                .encode_wide()
                .chain(Some(0))
                .collect();
            let parameters: Vec<u16> = format!("{FLAG} {}", selection.argument())
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let before = available();
            let mut info = SHELLEXECUTEINFOW {
                cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
                lpVerb: w!("runas"),
                lpFile: PCWSTR(path.as_ptr()),
                lpParameters: PCWSTR(parameters.as_ptr()),
                nShow: SW_HIDE.0,
                ..Default::default()
            };
            if let Err(e) = ShellExecuteExW(&mut info) {
                return Err(launch_error(e.code().0 as u32 & 0xFFFF));
            }
            if info.hProcess.is_invalid() {
                return Err(launch_error(6));
            }
            let process = Handle(info.hProcess);
            // Dedicated worker lane waits; the GUI and other device lanes stay responsive.
            if WaitForSingleObject(process.0, INFINITE) != WAIT_OBJECT_0 {
                return Err(crate::tr!(
                    "无法读取管理员清理结果",
                    "Could not wait for the elevated helper"
                )
                .into());
            }
            let mut code = 0;
            GetExitCodeProcess(process.0, &mut code).map_err(|e| e.to_string())?;
            let mut report = Report::decode(code, selection)?;
            report.available_before = before;
            report.available_after = available();
            Ok(report)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        unsafe fn privileges() -> std::collections::BTreeMap<(i32, u32), u32> {
            let mut token = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).unwrap();
            let token = Handle(token);
            let mut size = 0;
            let _ = GetTokenInformation(token.0, TokenPrivileges, None, 0, &mut size);
            let mut buffer = vec![0u64; (size as usize + 7) / 8];
            GetTokenInformation(
                token.0,
                TokenPrivileges,
                Some(buffer.as_mut_ptr().cast()),
                size,
                &mut size,
            )
            .unwrap();
            let state = &*buffer.as_ptr().cast::<TOKEN_PRIVILEGES>();
            std::slice::from_raw_parts(state.Privileges.as_ptr(), state.PrivilegeCount as usize)
                .iter()
                .map(|p| ((p.Luid.HighPart, p.Luid.LowPart), p.Attributes.0))
                .collect()
        }
        #[test]
        fn cleanup_privileges_are_restored_after_each_scoped_attempt() {
            unsafe {
                for name in [SE_INCREASE_QUOTA_NAME, SE_PROF_SINGLE_PROCESS_NAME] {
                    let before = privileges();
                    {
                        let guard = Privilege::enable(name);
                        if elevated() {
                            assert!(
                                guard.is_ok(),
                                "elevated Windows test token lacks cleanup privilege"
                            );
                        }
                    }
                    assert_eq!(
                        privileges(),
                        before,
                        "cleanup must not leave a privilege enabled"
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn helper_accepts_only_fixed_operations_and_no_extra_arguments() {
        for (name, selection) in [
            ("cache", Selection::Cache),
            ("standby", Selection::Standby),
            ("both", Selection::Both),
        ] {
            assert_eq!(request(&[FLAG.into(), name.into()]), Some(Ok(selection)));
        }
        for args in [
            vec![FLAG.into()],
            vec![FLAG.into(), "powershell".into()],
            vec![FLAG.into(), "both".into(), "--output=C:\\test".into()],
        ] {
            assert_eq!(command(args), Some(REJECTED));
        }
        assert_eq!(command([OsString::from("--settings")]), None);
    }
    #[test]
    fn helper_partial_results_are_preserved_and_wrong_or_crashed_helpers_rejected() {
        let mut calls = vec![];
        let report = selected(Selection::Both, |op| {
            calls.push(op);
            if op == Selection::Cache {
                Outcome::Privilege
            } else {
                Outcome::Success
            }
        });
        assert_eq!(calls, [Selection::Cache, Selection::Standby]);
        assert_eq!(
            Report::decode(report.encode(), Selection::Both),
            Ok(report.clone())
        );
        for code in [
            0,
            1,
            259,
            0xC000_0005,
            REJECTED,
            RESULT | 0x77,
            RESULT | 0x100,
        ] {
            assert!(Report::decode(code, Selection::Both).is_err(), "{code:x}");
        }
        assert!(Report::decode(report.encode(), Selection::Cache).is_err());
        for selection in [Selection::Cache, Selection::Standby] {
            let result = selected(selection, |_| Outcome::Success);
            assert_eq!(Report::decode(result.encode(), selection), Ok(result));
        }
    }
    #[test]
    fn administrator_cancellation_is_not_reported_as_success() {
        assert!(launch_error(1223).contains(crate::tr!("未执行", "no system cleanup")));
    }
}
