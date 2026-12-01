#[cfg(windows)]
use super::{win::Handle, Memory, Process, Target, TrimResult};
#[cfg(windows)]
use windows::Win32::{
    Foundation::{FILETIME, HANDLE},
    Security::{GetLengthSid, GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER},
    System::{ProcessStatus::*, SystemInformation::*, Threading::*},
};

#[cfg(windows)]
fn owner(process: HANDLE) -> Result<Vec<u8>, String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token).map_err(|e| e.to_string())?;
        let token = Handle(token);
        let mut size = 0;
        let _ = GetTokenInformation(token.0, TokenUser, None, 0, &mut size);
        let mut buffer = vec![0u64; (size as usize + 7) / 8];
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            size,
            &mut size,
        )
        .map_err(|e| e.to_string())?;
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        Ok(std::slice::from_raw_parts(
            user.User.Sid.0.cast::<u8>(),
            GetLengthSid(user.User.Sid) as usize,
        )
        .to_vec())
    }
}
#[cfg(windows)]
fn created(process: HANDLE) -> Result<u64, String> {
    unsafe {
        let (mut start, mut end, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        GetProcessTimes(process, &mut start, &mut end, &mut kernel, &mut user)
            .map_err(|e| e.to_string())?;
        Ok((start.dwHighDateTime as u64) << 32 | start.dwLowDateTime as u64)
    }
}
#[cfg(windows)]
fn working_set(process: HANDLE) -> Result<u64, String> {
    unsafe {
        let mut counters = PROCESS_MEMORY_COUNTERS::default();
        GetProcessMemoryInfo(
            process,
            &mut counters,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
        .map_err(|e| e.to_string())?;
        Ok(counters.WorkingSetSize as u64)
    }
}
#[cfg(windows)]
pub fn read() -> Result<Memory, String> {
    unsafe {
        let current = owner(GetCurrentProcess())?;
        let mut status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        GlobalMemoryStatusEx(&mut status).map_err(|e| e.to_string())?;
        let mut ids = vec![0u32; 2048];
        let mut used = 0;
        loop {
            EnumProcesses(ids.as_mut_ptr(), (ids.len() * 4) as u32, &mut used)
                .map_err(|e| e.to_string())?;
            if (used as usize) < ids.len() * 4 {
                break;
            }
            ids.resize(ids.len() * 2, 0);
        }
        let mut processes = Vec::new();
        for &pid in &ids[..used as usize / 4] {
            if pid == 0 {
                continue;
            }
            let Ok(handle) = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid)
            else {
                continue;
            };
            let handle = Handle(handle);
            if owner(handle.0).ok().as_ref() != Some(&current) {
                continue;
            }
            let (Ok(created), Ok(working_set)) = (created(handle.0), working_set(handle.0)) else {
                continue;
            };
            let mut path = vec![0u16; 32768];
            let mut length = path.len() as u32;
            if QueryFullProcessImageNameW(
                handle.0,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(path.as_mut_ptr()),
                &mut length,
            )
            .is_err()
            {
                continue;
            }
            let path = String::from_utf16_lossy(&path[..length as usize]);
            let name = path.rsplit(['\\', '/']).next().unwrap_or(&path).to_owned();
            processes.push(Process {
                target: Target { pid, created },
                name,
                working_set,
            });
        }
        processes.sort_by_key(|p| std::cmp::Reverse(p.working_set));
        Ok(Memory {
            total: status.ullTotalPhys,
            available: status.ullAvailPhys,
            processes,
        })
    }
}
#[cfg(windows)]
pub fn trim(targets: &[Target]) -> Result<TrimResult, String> {
    unsafe {
        if targets.is_empty() {
            return Err(crate::tr!("请先选择要整理的进程", "Select processes first").into());
        }
        let current = owner(GetCurrentProcess())?;
        let mut result = TrimResult::default();
        for target in targets.iter().collect::<std::collections::BTreeSet<_>>() {
            let outcome = (|| {
                let handle = Handle(
                    OpenProcess(
                        PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | PROCESS_SET_QUOTA,
                        false,
                        target.pid,
                    )
                    .map_err(|e| e.to_string())?,
                );
                if created(handle.0)? != target.created {
                    return Err(crate::tr!(
                        "进程已退出或被替换，请刷新",
                        "The process changed. Refresh the list."
                    )
                    .into());
                }
                if owner(handle.0)? != current {
                    return Err(crate::tr!(
                        "只能整理当前用户的进程",
                        "Only the current user's processes can be trimmed"
                    )
                    .into());
                }
                let before = working_set(handle.0)?;
                EmptyWorkingSet(handle.0).map_err(|e| e.to_string())?;
                Ok::<_, String>((before, working_set(handle.0)))
            })();
            match outcome {
                Ok((before, Ok(after))) => {
                    result.succeeded += 1;
                    result.before += before;
                    result.after += after;
                }
                Ok((_, Err(error))) => {
                    result.succeeded += 1;
                    result.unmeasured += 1;
                    if result.note.is_empty() {
                        result.note =
                            format!("PID {}: 整理成功，但无法读取结果：{error}", target.pid);
                    }
                }
                Err(error) => {
                    result.failed += 1;
                    if result.note.is_empty() {
                        result.note = format!("PID {}: {error}", target.pid);
                    }
                }
            }
        }
        Ok(result)
    }
}
