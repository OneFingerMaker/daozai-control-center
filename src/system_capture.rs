//! 截图/录屏：默认 Windows 工具，也可启动用户选择的程序或发送其全局快捷键。
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Screenshot,
    Recording,
}
impl Kind {
    pub fn index(self) -> usize {
        if self == Self::Screenshot {
            0
        } else {
            1
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Screenshot => crate::tr!("截图", "Screenshot"),
            Self::Recording => crate::tr!("录屏", "Recording"),
        }
    }
    pub fn shortcut(self) -> &'static str {
        if self == Self::Screenshot {
            "Win+Shift+S"
        } else {
            "Win+Shift+R"
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    System,
    Program,
    Shortcut,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tool {
    pub mode: Mode,
    pub program: String,
    /// Windows 参数原文，仅传给明确选择的 EXE；不经过命令解释器。
    pub arguments: String,
    pub shortcut: String,
}
impl Tool {
    pub fn validate(&self) -> Result<(), String> {
        if [&self.program, &self.arguments, &self.shortcut]
            .iter()
            .any(|s| s.contains(['\0', '\r', '\n']))
        {
            return Err(crate::tr!(
                "设置不能包含换行或空字符",
                "Settings cannot contain line breaks or null characters"
            )
            .into());
        }
        match self.mode {
            Mode::System => Ok(()),
            Mode::Program => {
                let path = std::path::Path::new(self.program.trim());
                if !path.is_absolute()
                    || !path
                        .extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
                {
                    return Err(crate::tr!(
                        "请选择工具的 EXE 完整路径",
                        "Choose the full path to the tool's EXE"
                    )
                    .into());
                }
                Ok(())
            }
            Mode::Shortcut => Shortcut::parse(&self.shortcut).map(|_| ()),
        }
    }
    pub fn summary(&self, kind: Kind) -> String {
        match self.mode {
            Mode::System => kind.shortcut().into(),
            Mode::Program => self.program.rsplit(['\\', '/']).next().unwrap_or("").into(),
            Mode::Shortcut => self.shortcut.clone(),
        }
    }
}

#[derive(Debug, PartialEq)]
struct Shortcut {
    keys: Vec<u16>,
}
impl Shortcut {
    fn parse(text: &str) -> Result<Self, String> {
        let invalid = || {
            crate::tr!(
                "请输入有效快捷键，如 F1、Ctrl+Alt+A、PrintScreen",
                "Enter a shortcut, e.g. F1, Ctrl+Alt+A or PrintScreen"
            )
            .to_owned()
        };
        let mut parts: Vec<_> = text
            .split(['+', '＋'])
            .map(|p| p.trim().to_ascii_uppercase())
            .collect();
        let key = parts.pop().ok_or_else(invalid)?;
        let key = match key.as_bytes() {
            [v @ (b'A'..=b'Z' | b'0'..=b'9')] => *v as u16,
            _ if matches!(key.as_str(), "PRINTSCREEN" | "PRTSC" | "PRTSCN") => 0x2C,
            _ if key == "SPACE" => 0x20,
            _ => {
                0x6F + key
                    .strip_prefix('F')
                    .and_then(|v| v.parse::<u16>().ok())
                    .filter(|v| (1..=24).contains(v))
                    .ok_or_else(invalid)?
            }
        };
        let mut keys = Vec::new();
        for part in parts {
            let modifier = match part.as_str() {
                "CTRL" | "CONTROL" => 0xA2,
                "ALT" => 0xA4,
                "SHIFT" => 0xA0,
                "WIN" | "WINDOWS" => 0x5B,
                _ => return Err(invalid()),
            };
            if keys.contains(&modifier) {
                return Err(invalid());
            }
            keys.push(modifier);
        }
        keys.push(key);
        Ok(Self { keys })
    }
    fn events(&self) -> Vec<(u16, bool)> {
        self.keys
            .iter()
            .map(|&key| (key, false))
            .chain(self.keys.iter().rev().map(|&key| (key, true)))
            .collect()
    }
}

pub struct Pending {
    pub kind: Kind,
    pub tool: Tool,
    at: Instant,
    hidden_at: Option<Instant>,
}

impl Pending {
    pub fn new(kind: Kind, tool: Tool) -> Self {
        Self {
            kind,
            tool,
            at: Instant::now(),
            hidden_at: None,
        }
    }
    pub fn mark_hidden(&mut self, now: Instant) {
        self.hidden_at.get_or_insert(now);
    }
    pub fn ready(&self, now: Instant) -> bool {
        self.hidden_at
            .is_some_and(|at| now.duration_since(at) >= Duration::from_millis(250))
    }
    pub fn expired(&self, now: Instant) -> bool {
        now.duration_since(self.at) >= Duration::from_secs(3)
    }
}

#[cfg(windows)]
pub fn modifiers_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
        .iter()
        .any(|key| unsafe { GetAsyncKeyState(key.0 as i32) } < 0)
}

#[cfg(windows)]
fn launch(
    kind: Kind,
    tool: &Tool,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    tool.validate()?;
    check_cancelled(cancelled)?;
    if tool.mode == Mode::Program {
        use std::os::windows::process::CommandExt;
        let path = std::path::Path::new(tool.program.trim());
        if !path.is_file() {
            return Err(crate::tr!(
                "未找到配置的截图/录屏程序，请重新选择",
                "Capture program not found. Choose it again."
            )
            .into());
        }
        check_cancelled(cancelled)?;
        let mut command = std::process::Command::new(path);
        command.raw_arg(&tool.arguments);
        if let Some(parent) = path.parent() {
            command.current_dir(parent);
        }
        crate::child_process::spawn(&mut command).map_err(|e| {
            format!(
                "{}：{e}",
                crate::tr!("工具启动失败", "Could not start capture tool")
            )
        })?;
        return Ok(());
    }
    if tool.mode == Mode::System && kind == Kind::Recording {
        use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
        #[link(name = "ntdll")]
        extern "system" {
            fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> i32;
        }
        let mut info = OSVERSIONINFOW {
            dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        if unsafe { RtlGetVersion(&mut info) } != 0 || info.dwBuildNumber < 22000 {
            return Err(crate::tr!(
                "区域录屏需要 Windows 11 和新版截图工具",
                "Region recording requires Windows 11 and an updated Snipping Tool"
            )
            .into());
        }
    }
    let shortcut = Shortcut::parse(if tool.mode == Mode::System {
        kind.shortcut()
    } else {
        &tool.shortcut
    })?;
    let input = |key, up| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                ..Default::default()
            },
        },
    };
    let inputs: Vec<_> = shortcut
        .events()
        .into_iter()
        .map(|(key, up)| input(VIRTUAL_KEY(key), up))
        .collect();
    check_cancelled(cancelled)?;
    if unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) } != inputs.len() as u32 {
        // 只释放本次注入的按键，防止部分注入后修饰键保持按下。
        let release: Vec<_> = shortcut
            .keys
            .iter()
            .rev()
            .map(|&key| input(VIRTUAL_KEY(key), true))
            .collect();
        unsafe {
            SendInput(&release, std::mem::size_of::<INPUT>() as i32);
        }
        return Err(crate::tr!(
            "截图快捷键发送失败，请检查工具是否以管理员运行",
            "Could not send capture shortcut. Check the tool's privilege level."
        )
        .into());
    }
    Ok(())
}

fn check_cancelled(cancelled: &std::sync::atomic::AtomicBool) -> Result<(), String> {
    if cancelled.load(std::sync::atomic::Ordering::Acquire) {
        Err(crate::tr!("启动请求已过期", "Launch request expired").into())
    } else {
        Ok(())
    }
}

pub struct Launch {
    rx: std::sync::mpsc::Receiver<Result<(), String>>,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    at: Instant,
}
impl Launch {
    pub fn poll(&self) -> Result<Result<(), String>, std::sync::mpsc::TryRecvError> {
        self.rx.try_recv()
    }
    pub fn expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.at) >= Duration::from_secs(10)
    }
}
impl Drop for Launch {
    fn drop(&mut self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Release);
    }
}

/// 程序启动及其磁盘检查在后台运行，避免外部工具拖慢岛仔的界面线程。
#[cfg(windows)]
pub fn start(kind: Kind, tool: Tool, ctx: eframe::egui::Context) -> Result<Launch, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cancellation = cancelled.clone();
    std::thread::Builder::new()
        .name("daozai-capture".into())
        .spawn(move || {
            let _ = tx.send(launch(kind, &tool, &cancellation));
            ctx.request_repaint();
        })
        .map_err(|e| e.to_string())?;
    Ok(Launch {
        rx,
        cancelled,
        at: Instant::now(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slow_launches_have_a_deadline_and_cancel_before_late_dispatch() {
        let (_tx, rx) = std::sync::mpsc::channel();
        let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let at = Instant::now();
        let request = Launch {
            rx,
            cancelled: cancelled.clone(),
            at,
        };
        assert!(!request.expired(at + Duration::from_secs(9)));
        assert!(request.expired(at + Duration::from_secs(10)));
        assert!(matches!(
            request.poll(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
        assert!(check_cancelled(&cancelled).is_ok());
        drop(request);
        assert!(
            check_cancelled(&cancelled).is_err(),
            "a completed disk check must not dispatch an expired request"
        );
    }
    #[cfg(windows)]
    #[test]
    fn custom_program_launch_preserves_spaces_and_windows_arguments() {
        if let Some(path) = std::env::var_os("DAOZAI_CAPTURE_PROBE") {
            let path = std::path::PathBuf::from(path);
            let temporary = path.with_extension("writing");
            std::fs::write(
                &temporary,
                serde_json::to_vec(&std::env::args().collect::<Vec<_>>()).unwrap(),
            )
            .unwrap();
            std::fs::rename(temporary, path).unwrap();
            return;
        }
        let _guard = crate::ui_tests::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!("daozai capture tool {}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let executable = root.join("capture tool.exe");
        let output = root.join("arguments.json");
        let _ = std::fs::remove_file(&output);
        std::fs::copy(std::env::current_exe().unwrap(), &executable).unwrap();
        std::env::set_var("DAOZAI_CAPTURE_PROBE", &output);
        let tool = Tool { mode: Mode::Program, program: executable.to_string_lossy().into_owned(),
            arguments: "--exact system_capture::tests::custom_program_launch_preserves_spaces_and_windows_arguments --test-threads=1 --skip \"unrelated filter with spaces & symbol\"".into(),
            ..Default::default() };
        let result = launch(
            Kind::Recording,
            &tool,
            &std::sync::atomic::AtomicBool::new(false),
        );
        std::env::remove_var("DAOZAI_CAPTURE_PROBE");
        result.unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !output.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let arguments: Vec<String> =
            serde_json::from_slice(&std::fs::read(&output).unwrap()).unwrap();
        assert_eq!(
            arguments.last().unwrap(),
            "unrelated filter with spaces & symbol"
        );
        assert_eq!(arguments[0], executable.to_string_lossy());
        // Let the child test runner finish before removing its executable on Windows.
        for _ in 0..100 {
            if std::fs::remove_file(&executable).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn capture_waits_for_the_island_to_hide_and_has_a_bounded_wait() {
        let mut request = Pending::new(Kind::Screenshot, Tool::default());
        assert!(
            !request.ready(request.at + Duration::from_secs(1)),
            "慢帧不能跳过实际隐藏"
        );
        let hidden = request.at + Duration::from_millis(500);
        request.mark_hidden(hidden);
        request.mark_hidden(hidden + Duration::from_millis(100));
        assert!(!request.ready(hidden + Duration::from_millis(249)));
        assert!(request.ready(hidden + Duration::from_millis(250)));
        assert!(!request.expired(request.at + Duration::from_secs(2)));
        assert!(request.expired(request.at + Duration::from_secs(3)));
    }
    #[test]
    fn custom_shortcuts_release_only_the_injected_keys_in_reverse_order() {
        assert_eq!(
            Shortcut::parse("Ctrl+Alt+A").unwrap().events(),
            vec![
                (0xA2, false),
                (0xA4, false),
                (0x41, false),
                (0x41, true),
                (0xA4, true),
                (0xA2, true)
            ]
        );
        for value in ["F1", "F24", "PrintScreen", "Win+Shift+S", "Ctrl ＋ Alt + 3"] {
            assert!(Shortcut::parse(value).is_ok(), "{value}");
        }
        for value in [
            "",
            "Ctrl",
            "Ctrl+",
            "Ctrl+Ctrl+A",
            "A+B",
            "F25",
            "F0",
            "Ctrl+Alt",
        ] {
            assert!(Shortcut::parse(value).is_err(), "{value}");
        }
    }
    #[test]
    fn legacy_capture_defaults_and_custom_settings_round_trip() {
        assert_eq!(Tool::default().mode, Mode::System);
        let tool = Tool {
            mode: Mode::Program,
            program: "C:\\工具\\Capture App.exe".into(),
            arguments: "--name \"my video\" --path C:\\视频".into(),
            shortcut: "F1".into(),
        };
        assert_eq!(
            serde_json::from_str::<Tool>(&serde_json::to_string(&tool).unwrap()).unwrap(),
            tool
        );
        assert_eq!(tool.summary(Kind::Recording), "Capture App.exe");
        let bad = Tool {
            mode: Mode::Program,
            program: "tool.cmd".into(),
            ..Default::default()
        };
        assert!(bad.validate().is_err());
    }
}
