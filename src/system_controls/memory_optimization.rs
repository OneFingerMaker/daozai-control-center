//! 手动系统内存优化。管理员权限仅存在于短时辅助进程中。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptimizeOptions {
    pub working_sets: bool,
    pub file_cache: bool,
    pub low_priority_standby: bool,
}

impl Default for OptimizeOptions {
    fn default() -> Self {
        Self {
            working_sets: true,
            file_cache: true,
            low_priority_standby: true,
        }
    }
}

impl OptimizeOptions {
    pub fn mask(self) -> u8 {
        self.working_sets as u8
            | (self.file_cache as u8) << 1
            | (self.low_priority_standby as u8) << 2
    }

    fn from_mask(mask: u8) -> Option<Self> {
        (mask != 0 && mask & !7 == 0).then_some(Self {
            working_sets: mask & 1 != 0,
            file_cache: mask & 2 != 0,
            low_priority_standby: mask & 4 != 0,
        })
    }

    fn includes(self, region: MemoryRegion) -> bool {
        self.mask() & region as u8 != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryRegion {
    WorkingSets = 1,
    FileCache = 2,
    LowPriorityStandby = 4,
}

impl MemoryRegion {
    pub const ALL: [Self; 3] = [Self::WorkingSets, Self::FileCache, Self::LowPriorityStandby];

    pub fn title(self) -> &'static str {
        match self {
            Self::WorkingSets => crate::tr!("系统工作集", "System working sets"),
            Self::FileCache => crate::tr!("系统文件缓存", "System file cache"),
            Self::LowPriorityStandby => crate::tr!("低优先级待机页", "Low-priority standby pages"),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::WorkingSets => crate::tr!(
                "整理系统进程工作集；再次访问时可能重新载入内存",
                "Trim system process working sets; pages may be loaded again"
            ),
            Self::FileCache => crate::tr!(
                "释放内存中的文件缓存，后续按需重新缓存",
                "Release cached file data; Windows can cache it again as needed"
            ),
            Self::LowPriorityStandby => crate::tr!(
                "仅清理优先级最低的待机页，保留其他待机缓存",
                "Purge only the lowest-priority standby pages, preserving other cached pages"
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum OptimizeStatus {
    Succeeded = 1,
    PrivilegeRequired = 2,
    AccessDenied = 3,
    Unsupported = 4,
    Failed = 5,
}

impl OptimizeStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Succeeded => crate::tr!("已完成", "Completed"),
            Self::PrivilegeRequired => crate::tr!("缺少系统特权", "Privilege required"),
            Self::AccessDenied => crate::tr!("访问被拒绝", "Access denied"),
            Self::Unsupported => crate::tr!("系统不支持", "Not supported"),
            Self::Failed => crate::tr!("未完成", "Failed"),
        }
    }

    fn from_error(code: u32) -> Self {
        match code {
            0 => Self::Succeeded,
            1300 | 1314 => Self::PrivilegeRequired,
            5 => Self::AccessDenied,
            1 | 50 | 120 => Self::Unsupported,
            _ => Self::Failed,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct OptimizeStep {
    pub region: MemoryRegion,
    pub status: OptimizeStatus,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OptimizeResult {
    pub before_available: u64,
    pub after_available: Option<u64>,
    pub steps: Vec<OptimizeStep>,
    pub note: String,
}

impl OptimizeResult {
    pub fn succeeded(&self) -> usize {
        self.steps
            .iter()
            .filter(|s| s.status == OptimizeStatus::Succeeded)
            .count()
    }
}

const HELPER_ARGUMENT: &str = "--memory-optimize";
// 高位同时校验协议版本，低 12 位每个分项占一个半字节。未选择的分项必须为零。
const REPORT_MARKER: u32 = 0xDA02_0000;

fn helper_options(
    args: impl IntoIterator<Item = std::ffi::OsString>,
) -> Option<Result<OptimizeOptions, ()>> {
    let mut args = args.into_iter();
    args.next();
    if args.next()?.to_str()? != HELPER_ARGUMENT {
        return None;
    }
    let options = args
        .next()
        .and_then(|v| v.to_str()?.parse::<u8>().ok())
        .and_then(OptimizeOptions::from_mask);
    Some(options.filter(|_| args.next().is_none()).ok_or(()))
}

fn decode_report(options: OptimizeOptions, code: u32) -> Result<Vec<OptimizeStep>, String> {
    let invalid = || {
        crate::tr!(
            "内存优化未返回有效结果，请重试",
            "Memory optimization returned no valid result. Try again."
        )
        .to_owned()
    };
    if options.mask() == 0 || code & !0xFFF != REPORT_MARKER {
        return Err(invalid());
    }
    let mut steps = Vec::new();
    for (i, region) in MemoryRegion::ALL.into_iter().enumerate() {
        let value = (code >> (i * 4)) & 0xF;
        if !options.includes(region) {
            if value != 0 {
                return Err(invalid());
            }
            continue;
        }
        let status = match value {
            1 => OptimizeStatus::Succeeded,
            2 => OptimizeStatus::PrivilegeRequired,
            3 => OptimizeStatus::AccessDenied,
            4 => OptimizeStatus::Unsupported,
            5 => OptimizeStatus::Failed,
            _ => return Err(invalid()),
        };
        steps.push(OptimizeStep { region, status });
    }
    Ok(steps)
}

#[cfg(windows)]
pub fn command(args: impl IntoIterator<Item = std::ffi::OsString>) -> Option<u32> {
    let options = match helper_options(args)? {
        Ok(options) => options,
        Err(()) => return Some(1),
    };
    let mut report = REPORT_MARKER;
    for (i, region) in MemoryRegion::ALL.into_iter().enumerate() {
        if options.includes(region) {
            report |= (OptimizeStatus::from_error(win::clean(region)) as u32) << (i * 4);
        }
    }
    Some(report)
}

#[cfg(windows)]
pub fn optimize(options: OptimizeOptions) -> Result<OptimizeResult, String> {
    if options.mask() == 0 {
        return Err(crate::tr!("请先选择优化范围", "Select at least one memory region").into());
    }
    let before_available = win::available()?;
    let code = win::run_helper(options)?;
    let steps = decode_report(options, code)?;
    let mut result = OptimizeResult {
        before_available,
        steps,
        ..Default::default()
    };
    match win::available() {
        Ok(available) => result.after_available = Some(available),
        Err(error) => result.note = error,
    }
    Ok(result)
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::system_controls::win::Handle;
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::{w, PCWSTR},
        Win32::{
            Foundation::{
                GetLastError, SetLastError, ERROR_SUCCESS, HANDLE, LUID, WAIT_OBJECT_0,
                WAIT_TIMEOUT,
            },
            Security::{
                AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES,
                SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
            },
            System::{
                Com::{
                    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
                    COINIT_DISABLE_OLE1DDE,
                },
                Memory::SetSystemFileCacheSize,
                SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
                Threading::{
                    GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, TerminateProcess,
                    WaitForSingleObject,
                },
            },
            UI::{
                Shell::{
                    ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
                    SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
                },
                WindowsAndMessaging::SW_HIDE,
            },
        },
    };

    // SystemMemoryListInformation / SYSTEM_MEMORY_LIST_COMMAND: phnt/ntexapi.h.
    // https://github.com/winsiderss/phnt/blob/master/ntexapi.h
    #[link(name = "ntdll")]
    extern "system" {
        fn NtSetSystemInformation(class: i32, info: *const std::ffi::c_void, length: u32) -> i32;
        fn RtlNtStatusToDosError(status: i32) -> u32;
    }

    pub(super) fn available() -> Result<u64, String> {
        let mut status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        unsafe { GlobalMemoryStatusEx(&mut status) }.map_err(|e| e.to_string())?;
        Ok(status.ullAvailPhys)
    }

    fn error_code(error: windows::core::Error) -> u32 {
        let code = error.code().0 as u32;
        if code & 0xFFFF_0000 == 0x8007_0000 {
            (code & 0xFFFF).max(1)
        } else {
            u32::MAX
        }
    }

    // 只在辅助进程中调用；启用的特权随这个进程退出释放。
    unsafe fn enable_privilege(name: PCWSTR) -> Result<Handle, u32> {
        let mut token = HANDLE::default();
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .map_err(error_code)?;
        let token = Handle(token);
        let mut luid = LUID::default();
        LookupPrivilegeValueW(None, name, &mut luid).map_err(error_code)?;
        let state = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        SetLastError(ERROR_SUCCESS);
        AdjustTokenPrivileges(token.0, false, Some(&state), 0, None, None).map_err(error_code)?;
        // API 返回成功也可能没有分配特权，必须单独检查。
        let error = GetLastError().0;
        if error != 0 {
            return Err(error);
        }
        Ok(token)
    }

    pub(super) fn clean(region: MemoryRegion) -> u32 {
        unsafe {
            let privilege = match region {
                MemoryRegion::FileCache => w!("SeIncreaseQuotaPrivilege"),
                _ => w!("SeProfileSingleProcessPrivilege"),
            };
            let _token = match enable_privilege(privilege) {
                Ok(token) => token,
                Err(error) => return error,
            };
            if region == MemoryRegion::FileCache {
                return match SetSystemFileCacheSize(usize::MAX, usize::MAX, 0) {
                    Ok(()) => 0,
                    Err(error) => error_code(error),
                };
            }
            let command: u32 = match region {
                MemoryRegion::WorkingSets => 2,        // MemoryEmptyWorkingSets
                MemoryRegion::LowPriorityStandby => 5, // MemoryPurgeLowPriorityStandbyList
                MemoryRegion::FileCache => unreachable!(),
            };
            let status = NtSetSystemInformation(80, (&command as *const u32).cast(), 4);
            if status >= 0 {
                0
            } else {
                RtlNtStatusToDosError(status)
            }
        }
    }

    pub(super) fn run_helper(options: OptimizeOptions) -> Result<u32, String> {
        // ShellExecuteEx 可能调用 Shell 扩展，需要在当前后台线程初始化 COM。
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
            .ok()
            .map_err(|e| e.to_string())?;
        struct ComGuard;
        impl Drop for ComGuard {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        let _com = ComGuard;
        let executable = std::env::current_exe().map_err(|e| e.to_string())?;
        let executable: Vec<u16> = executable.as_os_str().encode_wide().chain([0]).collect();
        let arguments =
            crate::system_controls::win::wide(&format!("{HELPER_ARGUMENT} {}", options.mask()));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(executable.as_ptr()),
            lpParameters: PCWSTR(arguments.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        unsafe {
            ShellExecuteExW(&mut info).map_err(|error| {
                if error.code() == windows::core::HRESULT::from_win32(1223) {
                    crate::tr!(
                        "已取消管理员授权，未执行系统优化",
                        "Administrator approval was canceled; system optimization did not run"
                    )
                    .into()
                } else {
                    format!(
                        "{}: {error}",
                        crate::tr!("无法启动内存优化", "Could not start memory optimization")
                    )
                }
            })?;
            if info.hProcess.is_invalid() {
                return Err(crate::tr!(
                    "无法读取内存优化进程",
                    "Could not access the memory optimization process"
                )
                .into());
            }
            let helper = Handle(info.hProcess);
            let wait = WaitForSingleObject(helper.0, 60_000);
            if wait != WAIT_OBJECT_0 {
                let error = GetLastError();
                TerminateProcess(helper.0, 1).map_err(|e| {
                    format!(
                        "{}: {e}",
                        crate::tr!(
                            "未能结束优化进程",
                            "Could not stop the optimization process"
                        )
                    )
                })?;
                if WaitForSingleObject(helper.0, 5_000) != WAIT_OBJECT_0 {
                    return Err(crate::tr!(
                        "优化进程仍在退出，请稍后重试",
                        "The optimization process is still exiting. Try again later."
                    )
                    .into());
                }
                return Err(if wait == WAIT_TIMEOUT {
                    crate::tr!(
                        "内存优化超时，已停止本次优化",
                        "Memory optimization timed out and was stopped"
                    )
                    .into()
                } else {
                    crate::system_controls::win::error("WaitForSingleObject", error.0)
                });
            }
            let mut code = 0;
            GetExitCodeProcess(helper.0, &mut code).map_err(|e| e.to_string())?;
            Ok(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_rejects_empty_unknown_or_extra_parameters() {
        let parse = |args: &[&str]| helper_options(args.iter().map(std::ffi::OsString::from));
        assert_eq!(parse(&["daozai", "--settings"]), None);
        for args in [
            vec!["daozai", HELPER_ARGUMENT],
            vec!["daozai", HELPER_ARGUMENT, "0"],
            vec!["daozai", HELPER_ARGUMENT, "8"],
            vec!["daozai", HELPER_ARGUMENT, "255"],
            vec!["daozai", HELPER_ARGUMENT, "7", "extra"],
            vec!["daozai", HELPER_ARGUMENT, "--settings"],
        ] {
            assert_eq!(parse(&args), Some(Err(())));
        }
        for mask in 1..=7 {
            let options = OptimizeOptions::from_mask(mask).unwrap();
            assert_eq!(options.mask(), mask);
            assert_eq!(
                parse(&["daozai", HELPER_ARGUMENT, &mask.to_string()]),
                Some(Ok(options))
            );
        }
    }

    #[test]
    fn report_requires_a_complete_matching_versioned_result() {
        let options = OptimizeOptions::default();
        let steps = decode_report(options, REPORT_MARKER | 0x421).unwrap();
        assert_eq!(steps[0].status, OptimizeStatus::Succeeded);
        assert_eq!(steps[1].status, OptimizeStatus::PrivilegeRequired);
        assert_eq!(steps[2].status, OptimizeStatus::Unsupported);
        let result = OptimizeResult {
            steps,
            ..Default::default()
        };
        assert_eq!(result.succeeded(), 1);
        for code in [
            0,
            1,
            REPORT_MARKER,
            REPORT_MARKER | 0x101,
            REPORT_MARKER | 0x611,
            0xDA01_0111,
        ] {
            assert!(decode_report(options, code).is_err(), "{code:X}");
        }
        let options = OptimizeOptions::from_mask(2).unwrap();
        assert_eq!(
            decode_report(options, REPORT_MARKER | 0x10).unwrap().len(),
            1
        );
        assert!(decode_report(options, REPORT_MARKER | 0x111).is_err());
    }

    #[test]
    fn windows_failures_are_not_reported_as_success() {
        assert_eq!(OptimizeStatus::from_error(0), OptimizeStatus::Succeeded);
        assert_eq!(
            OptimizeStatus::from_error(1300),
            OptimizeStatus::PrivilegeRequired
        );
        assert_eq!(
            OptimizeStatus::from_error(1314),
            OptimizeStatus::PrivilegeRequired
        );
        assert_eq!(OptimizeStatus::from_error(5), OptimizeStatus::AccessDenied);
        assert_eq!(OptimizeStatus::from_error(50), OptimizeStatus::Unsupported);
        assert_eq!(OptimizeStatus::from_error(87), OptimizeStatus::Failed);
    }
}
