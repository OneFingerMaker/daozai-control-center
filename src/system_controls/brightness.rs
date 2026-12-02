#[cfg(windows)]
use super::{win::text, Display};
#[cfg(windows)]
use windows::Win32::{
    Devices::Display::*,
    Foundation::{BOOL, LPARAM},
    Graphics::Gdi::*,
};

pub fn normalized_level(min: u32, current: u32, max: u32) -> Option<u32> {
    (max > min).then(|| {
        ((current.saturating_sub(min).min(max - min) as u64 * 100) / (max - min) as u64) as u32
    })
}
pub fn device_level(min: u32, max: u32, percent: u32) -> Result<u32, String> {
    if percent > 100 || max <= min {
        return Err("无效的亮度范围".into());
    }
    Ok(min + ((max - min) as u64 * percent as u64 / 100) as u32)
}
#[cfg(windows)]
struct Physical(PHYSICAL_MONITOR);
#[cfg(windows)]
impl Drop for Physical {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyPhysicalMonitor(self.0.hPhysicalMonitor);
        }
    }
}
#[cfg(windows)]
fn physical() -> Vec<(String, String, String, Physical)> {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut windows::Win32::Foundation::RECT,
        data: LPARAM,
    ) -> BOOL {
        let list = &mut *(data.0 as *mut Vec<(String, String, String, Physical)>);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(monitor, &mut info as *mut _ as *mut MONITORINFO).as_bool() {
            return BOOL(1);
        }
        let logical = text(&info.szDevice);
        let mut device = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        let _ = EnumDisplayDevicesW(
            windows::core::PCWSTR(info.szDevice.as_ptr()),
            0,
            &mut device,
            0,
        );
        let identity = text(&device.DeviceID);
        let mut count = 0;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count).is_err() {
            return BOOL(1);
        }
        let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
        if GetPhysicalMonitorsFromHMONITOR(monitor, &mut monitors).is_ok() {
            for (index, monitor) in monitors.into_iter().enumerate() {
                let description = monitor.szPhysicalMonitorDescription;
                let name = text(&description);
                let id = format!("ddc:{identity}:{logical}:{name}:{index}");
                list.push((id, identity.clone(), name, Physical(monitor)));
            }
        }
        BOOL(1)
    }
    let mut list = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut list as *mut _ as isize),
        );
    }
    list
}
#[cfg(windows)]
fn wmi(script: &str) -> Result<serde_json::Value, String> {
    use base64::Engine;
    use std::{
        io::Read,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    let prefix="[Console]::OutputEncoding=New-Object System.Text.UTF8Encoding($false);$ErrorActionPreference='Stop';";
    let encoded = base64::engine::general_purpose::STANDARD.encode(
        format!("{prefix}{script}")
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let path =
        std::path::PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut command = Command::new(path);
    command
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encoded])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x08000000);
    let mut child = command
        .spawn()
        .map_err(|e| format!("无法读取内置屏亮度：{e}"))?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let out = std::thread::spawn(move || {
        let mut v = Vec::new();
        stdout.take(65536).read_to_end(&mut v).map(|_| v)
    });
    let err = std::thread::spawn(move || {
        let mut v = Vec::new();
        stderr.take(65536).read_to_end(&mut v).map(|_| v)
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if start.elapsed() < Duration::from_secs(10) => {
                std::thread::sleep(Duration::from_millis(25))
            }
            other => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(if other.is_err() {
                    "内置屏亮度查询失败"
                } else {
                    "内置屏亮度查询超时"
                });
            }
        }
    };
    let output = out
        .join()
        .map_err(|_| "亮度读取线程失败")?
        .map_err(|e| e.to_string())?;
    let error = err
        .join()
        .map_err(|_| "亮度读取线程失败")?
        .map_err(|e| e.to_string())?;
    let status = status.map_err(str::to_owned)?;
    if !status.success() {
        return Err(format!(
            "内置屏亮度不可用：{}",
            String::from_utf8_lossy(&error)
                .chars()
                .take(180)
                .collect::<String>()
        ));
    }
    serde_json::from_slice(&output).map_err(|_| "内置屏亮度返回了无效数据".into())
}
#[cfg(windows)]
fn internal() -> Result<Vec<Display>, String> {
    let value=wmi("$a=@(Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightness | Where-Object Active | ForEach-Object { @{id=$_.InstanceName;level=[int]$_.CurrentBrightness} });ConvertTo-Json -InputObject $a -Compress")?;
    let rows = value.as_array().ok_or("内置屏亮度列表无效")?;
    rows.iter()
        .enumerate()
        .map(|(i, row)| {
            let id = row["id"].as_str().ok_or("内置屏标识缺失")?;
            let level = row["level"]
                .as_u64()
                .filter(|v| *v <= 100)
                .ok_or("内置屏亮度无效")? as u32;
            Ok(Display {
                id: format!("wmi:{id}"),
                name: format!("{} {}", crate::tr!("内置屏", "Built-in display"), i + 1),
                level: Some(level),
                note: String::new(),
            })
        })
        .collect()
}
#[cfg(windows)]
pub fn read() -> Result<Vec<Display>, String> {
    let inside = internal();
    let mut displays = inside.as_ref().ok().cloned().unwrap_or_default();
    for (id, identity, name, monitor) in physical() {
        if !identity.is_empty()
            && displays.iter().any(|d| {
                d.id.strip_prefix("wmi:")
                    .is_some_and(|s| s.to_uppercase().starts_with(&identity.to_uppercase()))
            })
        {
            continue;
        }
        let (mut min, mut current, mut max) = (0, 0, 0);
        let ok = unsafe {
            GetMonitorBrightness(monitor.0.hPhysicalMonitor, &mut min, &mut current, &mut max)
        } != 0;
        let level = ok.then(|| normalized_level(min, current, max)).flatten();
        displays.push(Display {
            id,
            name,
            level,
            note: if level.is_none() {
                crate::tr!(
                    "显示器或扩展坞不支持亮度控制，请检查 DDC/CI",
                    "Brightness unavailable. Check display or dock DDC/CI support."
                )
                .into()
            } else {
                String::new()
            },
        });
    }
    if displays.is_empty() {
        return Err(inside.err().unwrap_or_else(|| {
            crate::tr!(
                "未检测到可调节亮度的显示器",
                "No brightness-capable display detected"
            )
            .into()
        }));
    }
    Ok(displays)
}
#[cfg(windows)]
pub fn set(id: &str, level: u32) -> Result<(), String> {
    if level > 100 {
        return Err("亮度必须在 0–100 之间".into());
    }
    if let Some(instance) = id.strip_prefix("wmi:") {
        use base64::Engine;
        let encoded = base64::engine::general_purpose::STANDARD.encode(instance.as_bytes());
        let script=format!("$id=[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{encoded}'));$m=Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods | Where-Object {{$_.InstanceName -eq $id}};if(!$m){{throw 'Display disconnected'}};$r=Invoke-CimMethod -InputObject $m -MethodName WmiSetBrightness -Arguments @{{Timeout=[uint32]1;Brightness=[byte]{level}}};if($r.ReturnValue -ne 0){{throw 'Brightness rejected'}};ConvertTo-Json -InputObject @() -Compress");
        wmi(&script)?;
        return Ok(());
    }
    for (found, _, _, monitor) in physical() {
        if found == id {
            let (mut min, mut current, mut max) = (0, 0, 0);
            if unsafe {
                GetMonitorBrightness(monitor.0.hPhysicalMonitor, &mut min, &mut current, &mut max)
            } == 0
            {
                return Err("显示器不支持读取亮度".into());
            }
            let target = device_level(min, max, level)?;
            if unsafe { SetMonitorBrightness(monitor.0.hPhysicalMonitor, target) } == 0 {
                return Err("显示器拒绝了亮度设置，请检查 DDC/CI".into());
            }
            return Ok(());
        }
    }
    Err(crate::tr!(
        "显示器已断开，请刷新",
        "The display disconnected. Refresh the list."
    )
    .into())
}
