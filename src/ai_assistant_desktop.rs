//! Explicitly captured window pixels and narrowly scoped desktop input.
//! Capture and input are worker-only operations; this module never starts them
//! on construction, acquires screenshots automatically, or changes a plan.
use crate::ai_assistant::{KeyStroke, MouseButton, ScreenContext, ToolAction};
use image::{DynamicImage, ImageFormat, RgbaImage};
use std::{
    io::Cursor,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

const MAX_PIXELS: u64 = 24_000_000;
const MAX_CAPTURE_EDGE: u32 = 32_768;
const MAX_MODEL_EDGE: u32 = 1920;
const MAX_AGE: Duration = Duration::from_secs(120);
const CANCELLED: &str = "已停止桌面操作；已发送的输入不会撤销";
static SNAPSHOT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PhysicalRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}
impl PhysicalRect {
    fn size(self) -> Result<(u32, u32), String> {
        let width = i64::from(self.right) - i64::from(self.left);
        let height = i64::from(self.bottom) - i64::from(self.top);
        if width <= 0 || height <= 0 || width > i64::from(i32::MAX) || height > i64::from(i32::MAX)
        {
            return Err("目标窗口或桌面范围无效，请重新截图".into());
        }
        Ok((width as u32, height as u32))
    }
    fn intersection(self, other: Self) -> Result<Self, String> {
        let result = Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        result.size()?;
        Ok(result)
    }
    fn contains(self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DisplayGeometry {
    id: String,
    rect: PhysicalRect,
    dpi: u32,
}

#[derive(Clone, Debug)]
struct Binding {
    window: isize,
    process_id: u32,
    window_rect: PhysicalRect,
    capture_rect: PhysicalRect,
    virtual_rect: PhysicalRect,
    displays: Vec<DisplayGeometry>,
    dpi: u32,
    captured_at: Instant,
}

/// The public context is the exact resized image supplied for planning. Native
/// handles and desktop coordinates remain local and are never serialized.
#[derive(Clone)]
pub struct ScreenSnapshot {
    pub context: ScreenContext,
    pub pixels: Arc<RgbaImage>,
    pub png: Arc<Vec<u8>>,
    binding: Binding,
}
impl std::fmt::Debug for ScreenSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScreenSnapshot")
            .field("context", &self.context)
            .field("png_bytes", &self.png.len())
            .finish_non_exhaustive()
    }
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        Err(CANCELLED.into())
    } else {
        Ok(())
    }
}

fn capture_size(width: u32, height: u32) -> Result<(u32, u32), String> {
    if width == 0
        || height == 0
        || width > MAX_CAPTURE_EDGE
        || height > MAX_CAPTURE_EDGE
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        return Err("目标窗口超过截图限制（2400 万像素），请缩小窗口后重试".into());
    }
    let edge = width.max(height);
    if edge <= MAX_MODEL_EDGE {
        return Ok((width, height));
    }
    Ok((
        ((u64::from(width) * u64::from(MAX_MODEL_EDGE)) / u64::from(edge)).max(1) as u32,
        ((u64::from(height) * u64::from(MAX_MODEL_EDGE)) / u64::from(edge)).max(1) as u32,
    ))
}

fn snapshot_from_pixels(
    pixels: RgbaImage,
    label: String,
    binding: Binding,
    cancel: &AtomicBool,
) -> Result<ScreenSnapshot, String> {
    check_cancel(cancel)?;
    let (width, height) = capture_size(pixels.width(), pixels.height())?;
    let pixels = if (width, height) == pixels.dimensions() {
        pixels
    } else {
        image::imageops::resize(
            &pixels,
            width,
            height,
            image::imageops::FilterType::Triangle,
        )
    };
    check_cancel(cancel)?;
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(pixels.clone())
        .write_to(&mut output, ImageFormat::Png)
        .map_err(|_| "无法编码本次截图，请重试".to_owned())?;
    check_cancel(cancel)?;
    let id = SNAPSHOT_ID.fetch_add(1, Ordering::Relaxed);
    let context = ScreenContext {
        id,
        width,
        height,
        target_label: label,
    };
    context.validate()?;
    Ok(ScreenSnapshot {
        context,
        pixels: Arc::new(pixels),
        png: Arc::new(output.into_inner()),
        binding,
    })
}

/// Point centres are mapped from the resized image back into the visible
/// physical window rectangle. No logical DPI coordinates enter this mapping.
fn physical_point(snapshot: &ScreenSnapshot, x: u32, y: u32) -> Result<(i32, i32), String> {
    snapshot.context.validate()?;
    if x >= snapshot.context.width || y >= snapshot.context.height {
        return Err("鼠标坐标超出本次截图范围".into());
    }
    let (width, height) = snapshot.binding.capture_rect.size()?;
    let dx = ((2 * u64::from(x) + 1) * u64::from(width)) / (2 * u64::from(snapshot.context.width));
    let dy =
        ((2 * u64::from(y) + 1) * u64::from(height)) / (2 * u64::from(snapshot.context.height));
    let px = i64::from(snapshot.binding.capture_rect.left) + dx.min(u64::from(width - 1)) as i64;
    let py = i64::from(snapshot.binding.capture_rect.top) + dy.min(u64::from(height - 1)) as i64;
    Ok((px as i32, py as i32))
}

fn absolute_point(virtual_rect: PhysicalRect, point: (i32, i32)) -> Result<(i32, i32), String> {
    let (width, height) = virtual_rect.size()?;
    if width < 2 || height < 2 || !virtual_rect.contains(point.0, point.1) {
        return Err("鼠标坐标不在当前虚拟桌面内".into());
    }
    let normalize = |value: i32, origin: i32, size: u32| {
        let offset = i64::from(value) - i64::from(origin);
        ((offset * 65_535 + i64::from((size - 1) / 2)) / i64::from(size - 1)) as i32
    };
    Ok((
        normalize(point.0, virtual_rect.left, width),
        normalize(point.1, virtual_rect.top, height),
    ))
}

fn validate_action(action: &ToolAction, snapshot: &ScreenSnapshot) -> Result<(), String> {
    match action {
        ToolAction::MouseMove { x, y }
        | ToolAction::MouseClick { x, y, .. }
        | ToolAction::MouseScroll { x, y, .. } => {
            physical_point(snapshot, *x, *y)?;
        }
        ToolAction::TypeText { text } => {
            if text.is_empty() || text.chars().count() > 2000 || text.chars().any(char::is_control)
            {
                return Err("输入文字须为不含控制字符的单行文字，最多 2000 字符".into());
            }
        }
        ToolAction::KeyPress { .. } | ToolAction::Wait { .. } => {}
        _ => return Err("此操作不属于已批准的桌面输入工具".into()),
    }
    match action {
        ToolAction::MouseClick { count, .. } if !matches!(count, 1 | 2) => {
            Err("点击次数只能为 1 或 2".into())
        }
        ToolAction::MouseScroll { ticks, .. } if *ticks == 0 || !(-10..=10).contains(ticks) => {
            Err("滚动格数须为正负 1–10".into())
        }
        ToolAction::Wait { milliseconds } if !(1..=5000).contains(milliseconds) => {
            Err("等待须为 1–5000 毫秒".into())
        }
        _ => Ok(()),
    }
}

/// Synchronous worker entry, called only after the user requests a capture and
/// the host has temporarily hidden its own island and completed its countdown.
pub fn capture_sync(cancel: &AtomicBool) -> Result<ScreenSnapshot, String> {
    check_cancel(cancel)?;
    #[cfg(windows)]
    {
        win::capture(cancel)
    }
    #[cfg(not(windows))]
    {
        Err("截图识别与桌面输入仅支持 Windows".into())
    }
}

/// A session is tied to a captured window and a single approved plan. Its global
/// emergency shortcut exists only for this session and shares the runner's stop
/// flag. Construct on the execution worker after explicit Start, never in UI.
pub struct InputSession {
    snapshot: Arc<ScreenSnapshot>,
    cancel: Arc<AtomicBool>,
    #[cfg(windows)]
    _hotkey: win::Hotkey,
}
impl InputSession {
    pub fn begin(snapshot: Arc<ScreenSnapshot>, cancel: Arc<AtomicBool>) -> Result<Self, String> {
        check_cancel(&cancel)?;
        snapshot.context.validate()?;
        if snapshot.binding.captured_at.elapsed() > MAX_AGE {
            return Err("截图已超过 120 秒，请重新截图并生成计划".into());
        }
        #[cfg(windows)]
        {
            let _dpi = win::DpiScope::new()?;
            win::validate_binding(&snapshot.binding, false)?;
            let hotkey = win::Hotkey::start(cancel.clone())?;
            check_cancel(&cancel)?;
            win::restore_target(&snapshot.binding, &cancel)?;
            win::validate_binding(&snapshot.binding, true)?;
            Ok(Self {
                snapshot,
                cancel,
                _hotkey: hotkey,
            })
        }
        #[cfg(not(windows))]
        {
            Err("截图识别与桌面输入仅支持 Windows".into())
        }
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }
    pub fn execute(&mut self, action: &ToolAction) -> Result<String, String> {
        check_cancel(&self.cancel)?;
        validate_action(action, &self.snapshot)?;
        #[cfg(windows)]
        {
            win::execute(self, action)
        }
        #[cfg(not(windows))]
        {
            Err("截图识别与桌面输入仅支持 Windows".into())
        }
    }
}

/// Exact paired key sequence, expressed without platform handles so that tests
/// can verify the allowed key catalogue and release ordering without injection.
fn key_sequence(key: KeyStroke) -> Vec<(u16, bool)> {
    let (modifier, vk) = match key {
        KeyStroke::Enter => (None, 0x0d),
        KeyStroke::Tab => (None, 0x09),
        KeyStroke::Escape => (None, 0x1b),
        KeyStroke::Backspace => (None, 0x08),
        KeyStroke::Delete => (None, 0x2e),
        KeyStroke::Home => (None, 0x24),
        KeyStroke::End => (None, 0x23),
        KeyStroke::PageUp => (None, 0x21),
        KeyStroke::PageDown => (None, 0x22),
        KeyStroke::ArrowUp => (None, 0x26),
        KeyStroke::ArrowDown => (None, 0x28),
        KeyStroke::ArrowLeft => (None, 0x25),
        KeyStroke::ArrowRight => (None, 0x27),
        KeyStroke::SelectAll => (Some(0x11), 0x41),
        KeyStroke::Copy => (Some(0x11), 0x43),
        KeyStroke::Undo => (Some(0x11), 0x5a),
        KeyStroke::Redo => (Some(0x11), 0x59),
        KeyStroke::Find => (Some(0x11), 0x46),
        KeyStroke::Save => (Some(0x11), 0x53),
    };
    modifier
        .into_iter()
        .map(|vk| (vk, false))
        .chain([(vk, false), (vk, true)])
        .chain(modifier.into_iter().map(|vk| (vk, true)))
        .collect()
}

#[cfg(windows)]
#[path = "ai_assistant_desktop_win.rs"]
mod win;

/// UI-only fixture. Its null native window identity deliberately cannot pass
/// InputSession validation on Windows; constructing it performs no native calls.
#[cfg(test)]
pub(crate) fn test_snapshot(width: u32, height: u32) -> ScreenSnapshot {
    capture_size(width, height).expect("valid synthetic screenshot dimensions");
    let rect = PhysicalRect {
        left: 0,
        top: 0,
        right: width as i32,
        bottom: height as i32,
    };
    let binding = Binding {
        window: 0,
        process_id: 0,
        window_rect: rect,
        capture_rect: rect,
        virtual_rect: rect,
        displays: Vec::new(),
        dpi: 96,
        captured_at: Instant::now(),
    };
    let pixels = RgbaImage::from_fn(width, height, |x, y| {
        let panel = x > width / 8 && x < width * 7 / 8 && y > height / 5 && y < height * 4 / 5;
        image::Rgba(if panel {
            [44, 70, 93, 255]
        } else {
            [20, 25, 34, 255]
        })
    });
    snapshot_from_pixels(
        pixels,
        "测试窗口（合成截图）".into(),
        binding,
        &AtomicBool::new(false),
    )
    .expect("encode synthetic screenshot")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn synthetic() -> ScreenSnapshot {
        let binding = Binding {
            window: 0,
            process_id: 0,
            window_rect: PhysicalRect {
                left: -3840,
                top: -200,
                right: 0,
                bottom: 1960,
            },
            capture_rect: PhysicalRect {
                left: -3840,
                top: -200,
                right: 0,
                bottom: 1960,
            },
            virtual_rect: PhysicalRect {
                left: -3840,
                top: -200,
                right: 1920,
                bottom: 1960,
            },
            displays: Vec::new(),
            dpi: 144,
            captured_at: Instant::now(),
        };
        snapshot_from_pixels(
            RgbaImage::new(3840, 2160),
            "测试目标".into(),
            binding,
            &AtomicBool::new(false),
        )
        .unwrap()
    }
    #[test]
    fn screenshot_mapping_preserves_negative_monitor_coordinates_and_scaled_edges() {
        let screenshot = synthetic();
        assert_eq!(
            (screenshot.context.width, screenshot.context.height),
            (1920, 1080)
        );
        assert_eq!(physical_point(&screenshot, 0, 0).unwrap(), (-3839, -199));
        assert_eq!(physical_point(&screenshot, 1919, 1079).unwrap(), (-1, 1959));
        assert!(physical_point(&screenshot, 1920, 0).is_err());
        assert_eq!(
            absolute_point(screenshot.binding.virtual_rect, (-3840, -200)).unwrap(),
            (0, 0)
        );
        assert_eq!(
            absolute_point(screenshot.binding.virtual_rect, (1919, 1959)).unwrap(),
            (65535, 65535)
        );
        assert!(absolute_point(screenshot.binding.virtual_rect, (1920, 0)).is_err());
    }
    #[test]
    fn screenshot_encoding_is_real_png_with_bounded_dimensions() {
        let screenshot = synthetic();
        assert_eq!(
            image::load_from_memory(&screenshot.png)
                .unwrap()
                .to_rgba8()
                .dimensions(),
            (1920, 1080)
        );
        assert_eq!(capture_size(640, 480).unwrap(), (640, 480));
        assert_eq!(capture_size(600, 3000).unwrap(), (384, 1920));
        assert!(capture_size(0, 1).is_err());
        assert!(capture_size(8000, 4000).is_err());
    }
    #[test]
    fn desktop_input_validation_rejects_undeclared_actions_and_unbounded_arguments() {
        let screenshot = synthetic();
        for action in [
            ToolAction::TypeText {
                text: "line\nbreak".into(),
            },
            ToolAction::TypeText {
                text: "x".repeat(2001),
            },
            ToolAction::MouseClick {
                x: 0,
                y: 0,
                button: MouseButton::Left,
                count: 3,
            },
            ToolAction::MouseScroll {
                x: 0,
                y: 0,
                ticks: 11,
            },
            ToolAction::Wait { milliseconds: 0 },
            ToolAction::OpenTarget {
                target_id: "notepad".into(),
            },
        ] {
            assert!(validate_action(&action, &screenshot).is_err());
        }
        assert!(validate_action(
            &ToolAction::TypeText {
                text: "中文😀".into()
            },
            &screenshot
        )
        .is_ok());
    }
    #[test]
    fn every_supported_shortcut_has_balanced_press_and_release_order() {
        for key in [
            KeyStroke::Enter,
            KeyStroke::Tab,
            KeyStroke::Escape,
            KeyStroke::Backspace,
            KeyStroke::Delete,
            KeyStroke::Home,
            KeyStroke::End,
            KeyStroke::PageUp,
            KeyStroke::PageDown,
            KeyStroke::ArrowUp,
            KeyStroke::ArrowDown,
            KeyStroke::ArrowLeft,
            KeyStroke::ArrowRight,
            KeyStroke::SelectAll,
            KeyStroke::Copy,
            KeyStroke::Undo,
            KeyStroke::Redo,
            KeyStroke::Find,
            KeyStroke::Save,
        ] {
            let sequence = key_sequence(key);
            let mut down = Vec::new();
            for (key, up) in sequence {
                if up {
                    assert_eq!(down.pop(), Some(key));
                } else {
                    down.push(key);
                }
            }
            assert!(down.is_empty());
        }
    }
    #[test]
    fn cancellation_prevents_capture_or_session_setup_before_any_native_call() {
        let cancelled = Arc::new(AtomicBool::new(true));
        assert!(capture_sync(&cancelled).unwrap_err().contains("停止"));
        let screenshot = Arc::new(synthetic());
        assert!(InputSession::begin(screenshot, cancelled)
            .err()
            .unwrap()
            .contains("停止"));
    }
    #[cfg(not(windows))]
    #[test]
    fn non_windows_capture_and_input_never_report_success() {
        assert!(capture_sync(&AtomicBool::new(false))
            .unwrap_err()
            .contains("Windows"));
        assert!(
            InputSession::begin(Arc::new(synthetic()), Arc::new(AtomicBool::new(false)))
                .err()
                .unwrap()
                .contains("Windows")
        );
    }
}
