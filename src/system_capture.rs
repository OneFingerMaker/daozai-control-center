//! 调用 Windows 原生截图快捷操作。输入注入成功仅表示快捷键已送出，不表示已录制。
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Screenshot, Recording }

pub struct Pending {
    pub kind: Kind,
    at: Instant,
    hidden_at: Option<Instant>,
}

impl Pending {
    pub fn new(kind: Kind) -> Self { Self { kind, at: Instant::now(), hidden_at: None } }
    pub fn mark_hidden(&mut self, now: Instant) { self.hidden_at.get_or_insert(now); }
    pub fn ready(&self, now: Instant) -> bool { self.hidden_at.is_some_and(|at| now.duration_since(at) >= Duration::from_millis(250)) }
    pub fn expired(&self, now: Instant) -> bool { now.duration_since(self.at) >= Duration::from_secs(3) }
}

#[cfg(windows)]
pub fn modifiers_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].iter()
        .any(|key| unsafe { GetAsyncKeyState(key.0 as i32) } < 0)
}

#[cfg(windows)]
pub fn launch(kind: Kind) -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    if kind == Kind::Recording {
        use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
        #[link(name = "ntdll")]
        extern "system" { fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> i32; }
        let mut info = OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
        if unsafe { RtlGetVersion(&mut info) } != 0 || info.dwBuildNumber < 22000 {
            return Err(crate::tr!("区域录屏需要 Windows 11 和新版截图工具", "Region recording requires Windows 11 and an updated Snipping Tool").into());
        }
    }
    let key = VIRTUAL_KEY(match kind { Kind::Screenshot => 0x53, Kind::Recording => 0x52 });
    let input = |key, up| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT {
        wVk: key, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default()
    } } };
    let inputs = [input(VK_LWIN, false), input(VK_SHIFT, false), input(key, false), input(key, true), input(VK_SHIFT, true), input(VK_LWIN, true)];
    if unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) } != inputs.len() as u32 {
        // 只释放本次注入的按键，防止部分注入后修饰键保持按下。
        let release = [input(key, true), input(VK_SHIFT, true), input(VK_LWIN, true)];
        unsafe { SendInput(&release, std::mem::size_of::<INPUT>() as i32); }
        return Err(crate::tr!("无法打开系统截图工具，请检查当前桌面权限", "Could not open Snipping Tool. Check the current desktop permissions.").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capture_waits_for_the_island_to_hide_and_has_a_bounded_wait() {
        let mut request = Pending::new(Kind::Screenshot);
        assert!(!request.ready(request.at + Duration::from_secs(1)), "慢帧不能跳过实际隐藏");
        let hidden = request.at + Duration::from_millis(500);
        request.mark_hidden(hidden);
        request.mark_hidden(hidden + Duration::from_millis(100));
        assert!(!request.ready(hidden + Duration::from_millis(249)));
        assert!(request.ready(hidden + Duration::from_millis(250)));
        assert!(!request.expired(request.at + Duration::from_secs(2)));
        assert!(request.expired(request.at + Duration::from_secs(3)));
    }
}
