//! Windows-only implementation. Every public caller runs on a background worker.
use super::*;
use std::{mem::size_of, sync::mpsc, thread};
use windows::Win32::{
    Foundation::{HANDLE, HWND, POINT, RECT},
    Graphics::{
        Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS},
        Gdi::*,
    },
    System::{StationsAndDesktops::*, Threading::GetCurrentProcessId},
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub(super) struct DpiScope(DPI_AWARENESS_CONTEXT);
impl DpiScope {
    pub(super) fn new() -> Result<Self, String> {
        let old =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        if old.0.is_null() {
            Err("无法使用物理像素坐标，请检查 Windows 版本后重试".into())
        } else {
            Ok(Self(old))
        }
    }
}
impl Drop for DpiScope {
    fn drop(&mut self) {
        unsafe {
            let _ = SetThreadDpiAwarenessContext(self.0);
        }
    }
}

fn desktop_available() -> Result<(), String> {
    unsafe {
        let desktop = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS)
            .map_err(|_| "当前桌面不可访问，已停止；请解锁或关闭系统授权界面".to_owned())?;
        let mut text = [0_u16; 128];
        let result = GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(text.as_mut_ptr().cast()),
            (text.len() * 2) as u32,
            None,
        );
        let _ = CloseDesktop(desktop);
        result.map_err(|_| "无法确认当前输入桌面，已停止操作".to_owned())?;
        let len = text.iter().position(|v| *v == 0).unwrap_or(text.len());
        if !String::from_utf16_lossy(&text[..len]).eq_ignore_ascii_case("Default") {
            return Err("当前处于锁屏或系统安全桌面，已停止操作".into());
        }
        Ok(())
    }
}

fn physical_rect(rect: RECT) -> PhysicalRect {
    PhysicalRect {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

fn window_rect(window: HWND) -> Result<PhysicalRect, String> {
    unsafe {
        let mut rect = RECT::default();
        if DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut rect as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
        .is_err()
        {
            GetWindowRect(window, &mut rect).map_err(|_| "无法读取目标窗口范围".to_owned())?;
        }
        let rect = physical_rect(rect);
        rect.size()?;
        Ok(rect)
    }
}

fn virtual_rect() -> Result<PhysicalRect, String> {
    unsafe {
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let height = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if width <= 1 || height <= 1 {
            return Err("无法读取当前虚拟桌面范围".into());
        }
        let right = left.checked_add(width).ok_or("虚拟桌面宽度无效")?;
        let bottom = top.checked_add(height).ok_or("虚拟桌面高度无效")?;
        Ok(PhysicalRect {
            left,
            top,
            right,
            bottom,
        })
    }
}

fn displays() -> Result<Vec<DisplayGeometry>, String> {
    let mut geometry: Vec<_> = crate::display_layout::connected()
        .into_iter()
        .map(|display| DisplayGeometry {
            id: display.id,
            dpi: display.dpi,
            rect: PhysicalRect {
                left: display.bounds.left,
                top: display.bounds.top,
                right: display.bounds.right,
                bottom: display.bounds.bottom,
            },
        })
        .collect();
    if geometry.is_empty() {
        return Err("未检测到可用显示器，已停止操作".into());
    }
    geometry.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(geometry)
}

fn root_window(window: HWND) -> HWND {
    unsafe { GetAncestor(window, GA_ROOT) }
}
fn foreground() -> HWND {
    root_window(unsafe { GetForegroundWindow() })
}
fn target(binding: &Binding) -> HWND {
    HWND(binding.window as *mut core::ffi::c_void)
}

pub(super) fn validate_binding(binding: &Binding, require_focus: bool) -> Result<(), String> {
    desktop_available()?;
    let window = target(binding);
    unsafe {
        if !IsWindow(window).as_bool()
            || !IsWindowVisible(window).as_bool()
            || IsIconic(window).as_bool()
        {
            return Err("目标窗口已关闭、隐藏或最小化，请重新截图并生成计划".into());
        }
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        if pid == 0 || pid != binding.process_id || pid == GetCurrentProcessId() {
            return Err("目标窗口身份已变化，已停止操作".into());
        }
        if GetDpiForWindow(window) != binding.dpi || window_rect(window)? != binding.window_rect {
            return Err("目标窗口位置、大小或缩放已变化，请重新截图并生成计划".into());
        }
    }
    if virtual_rect()? != binding.virtual_rect || displays()? != binding.displays {
        return Err("显示器布局或缩放已变化，请重新截图并生成计划".into());
    }
    if require_focus && foreground() != window {
        return Err("前台已切换到其他窗口，已停止后续输入；请重新截图规划".into());
    }
    Ok(())
}

pub(super) fn restore_target(binding: &Binding, cancel: &AtomicBool) -> Result<(), String> {
    check_cancel(cancel)?;
    let window = target(binding);
    if foreground() != window {
        // This is the one explicit focus restore after Start. Execution never
        // repeats this when a person or another application changes the focus.
        if !unsafe { SetForegroundWindow(window) }.as_bool() {
            return Err("无法激活本次目标窗口；请切回目标后重新开始".into());
        }
    }
    let start = Instant::now();
    while foreground() != window && start.elapsed() < Duration::from_millis(500) {
        check_cancel(cancel)?;
        thread::sleep(Duration::from_millis(10));
    }
    check_cancel(cancel)?;
    if foreground() != window {
        return Err("目标窗口未获得输入焦点，未发送键鼠操作".into());
    }
    Ok(())
}

struct CaptureResources {
    screen: HDC,
    memory: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
}
impl Drop for CaptureResources {
    fn drop(&mut self) {
        unsafe {
            if !self.memory.is_invalid() && !self.previous.is_invalid() {
                let _ = SelectObject(self.memory, self.previous);
            }
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            }
            if !self.memory.is_invalid() {
                let _ = DeleteDC(self.memory);
            }
            if !self.screen.is_invalid() {
                let _ = ReleaseDC(None, self.screen);
            }
        }
    }
}

fn capture_pixels(rect: PhysicalRect, cancel: &AtomicBool) -> Result<RgbaImage, String> {
    let (width, height) = rect.size()?;
    capture_size(width, height)?;
    check_cancel(cancel)?;
    unsafe {
        let mut resources = CaptureResources {
            screen: GetDC(None),
            memory: HDC::default(),
            bitmap: HBITMAP::default(),
            previous: HGDIOBJ::default(),
        };
        if resources.screen.is_invalid() {
            return Err("无法访问当前屏幕，未取得截图".into());
        }
        resources.memory = CreateCompatibleDC(resources.screen);
        if resources.memory.is_invalid() {
            return Err("无法创建截图缓冲区".into());
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        resources.bitmap =
            CreateDIBSection(resources.memory, &info, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|_| "无法分配截图像素缓冲区".to_owned())?;
        resources.previous = SelectObject(resources.memory, HGDIOBJ(resources.bitmap.0));
        if resources.previous.is_invalid() || bits.is_null() {
            return Err("无法准备截图像素缓冲区".into());
        }
        BitBlt(
            resources.memory,
            0,
            0,
            width as i32,
            height as i32,
            resources.screen,
            rect.left,
            rect.top,
            SRCCOPY | CAPTUREBLT,
        )
        .map_err(|_| "屏幕截图失败，请检查目标窗口".to_owned())?;
        if !GdiFlush().as_bool() {
            return Err("截图像素读取失败".into());
        }
        check_cancel(cancel)?;
        let bytes =
            std::slice::from_raw_parts(bits.cast::<u8>(), width as usize * height as usize * 4);
        let mut pixels = Vec::with_capacity(bytes.len());
        for row in bytes.chunks_exact(width as usize * 4) {
            check_cancel(cancel)?;
            for bgra in row.chunks_exact(4) {
                pixels.extend_from_slice(&[bgra[2], bgra[1], bgra[0], 255]);
            }
        }
        RgbaImage::from_raw(width, height, pixels).ok_or_else(|| "截图像素尺寸无效".into())
    }
}

pub(super) fn capture(cancel: &AtomicBool) -> Result<ScreenSnapshot, String> {
    check_cancel(cancel)?;
    let _dpi = DpiScope::new()?;
    desktop_available()?;
    let window = foreground();
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
    }
    if window.0.is_null() || pid == 0 || pid == unsafe { GetCurrentProcessId() } {
        return Err("请在倒计时内切换到要操作的应用窗口，不能截取岛仔自身".into());
    }
    let window_rect = window_rect(window)?;
    let virtual_rect = virtual_rect()?;
    let capture_rect = window_rect.intersection(virtual_rect)?;
    let (width, height) = capture_rect.size()?;
    capture_size(width, height)?;
    let mut affinity = 0;
    if unsafe { GetWindowDisplayAffinity(window, &mut affinity) }.is_ok() && affinity != 0 {
        return Err("目标窗口已启用截图保护，未获取截图".into());
    }
    let dpi = unsafe { GetDpiForWindow(window) };
    if dpi == 0 {
        return Err("无法确认目标窗口缩放，未取得截图".into());
    }
    let binding = Binding {
        window: window.0 as isize,
        process_id: pid,
        window_rect,
        capture_rect,
        virtual_rect,
        displays: displays()?,
        dpi,
        captured_at: Instant::now(),
    };
    validate_binding(&binding, true)?;
    let mut text = [0_u16; 240];
    let len = unsafe { GetWindowTextW(window, &mut text) }.max(0) as usize;
    let label: String = String::from_utf16_lossy(&text[..len.min(text.len())])
        .chars()
        .filter(|c| !c.is_control())
        .take(100)
        .collect();
    let label = if label.trim().is_empty() {
        "已选择的应用窗口".to_owned()
    } else {
        label
    };
    let pixels = capture_pixels(capture_rect, cancel)?;
    validate_binding(&binding, true)?;
    snapshot_from_pixels(pixels, label, binding, cancel)
}

pub(super) struct Hotkey {
    closed: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Hotkey {
    pub(super) fn start(cancel: Arc<AtomicBool>) -> Result<Self, String> {
        const ID: i32 = 0x0da1;
        let closed = Arc::new(AtomicBool::new(false));
        let flag = closed.clone();
        let (sender, receiver) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("ai-emergency-stop".into())
            .spawn(move || {
                let registered = unsafe {
                    RegisterHotKey(
                        None,
                        ID,
                        MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                        VK_F10.0 as u32,
                    )
                };
                if registered.is_err() {
                    let _ = sender.send(Err(
                        "无法注册 Ctrl+Alt+F10 停止快捷键（可能已被占用），未开始桌面操作"
                            .to_owned(),
                    ));
                    return;
                }
                if sender.send(Ok(())).is_err() {
                    unsafe {
                        let _ = UnregisterHotKey(None, ID);
                    }
                    return;
                }
                while !flag.load(Ordering::Acquire) {
                    let mut message = MSG::default();
                    while unsafe {
                        PeekMessageW(&mut message, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE)
                    }
                    .as_bool()
                    {
                        if message.wParam.0 == ID as usize {
                            cancel.store(true, Ordering::Release);
                        }
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                unsafe {
                    let _ = UnregisterHotKey(None, ID);
                }
            })
            .map_err(|_| "无法启动停止快捷键监听，未开始桌面操作".to_owned())?;
        let guard = Self {
            closed,
            thread: Some(worker),
        };
        match receiver.recv_timeout(Duration::from_secs(2)) {
            Ok(Ok(())) => Ok(guard),
            Ok(Err(error)) => Err(error),
            Err(_) => Err("停止快捷键未能就绪，未开始桌面操作".into()),
        }
    }
}
impl Drop for Hotkey {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn physical_input_released() -> Result<(), String> {
    let pressed = [
        VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, VK_LBUTTON, VK_RBUTTON, VK_MBUTTON,
    ]
    .iter()
    .any(|key| unsafe { GetAsyncKeyState(key.0 as i32) } < 0);
    if pressed {
        Err("检测到正在按住的辅助键或鼠标键，已停止输入；请松开后重新规划".into())
    } else {
        Ok(())
    }
}

fn preflight(session: &InputSession) -> Result<(), String> {
    check_cancel(&session.cancel)?;
    validate_binding(&session.snapshot.binding, true)?;
    physical_input_released()?;
    check_cancel(&session.cancel)
}

fn point_for(session: &InputSession, x: u32, y: u32) -> Result<(i32, i32), String> {
    let point = physical_point(&session.snapshot, x, y)?;
    let at = root_window(unsafe {
        WindowFromPoint(POINT {
            x: point.0,
            y: point.1,
        })
    });
    if at != target(&session.snapshot.binding) {
        return Err("截图中的目标位置已被其他窗口遮挡，已停止输入；请重新截图规划".into());
    }
    absolute_point(session.snapshot.binding.virtual_rect, point)
}

fn mouse_input(flags: MOUSE_EVENT_FLAGS, x: i32, y: i32, data: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: x,
                dy: y,
                mouseData: data,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

// Put the authorized position on the button/wheel event itself. A separate
// earlier move would allow intervening pointer movement to redirect the action.
fn positioned_mouse_input(point: (i32, i32), action: MOUSE_EVENT_FLAGS, data: u32) -> INPUT {
    mouse_input(
        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK | action,
        point.0,
        point.1,
        data,
    )
}

fn keyboard_input(key: u16, up: bool) -> INPUT {
    let mut flags = if up {
        KEYEVENTF_KEYUP
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    if (0x21..=0x28).contains(&key) || key == 0x2e {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(key),
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}
fn unicode_input(unit: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wScan: unit,
                dwFlags: KEYEVENTF_UNICODE
                    | if up {
                        KEYEVENTF_KEYUP
                    } else {
                        KEYBD_EVENT_FLAGS(0)
                    },
                ..Default::default()
            },
        },
    }
}

/// On partial injection or unwind, release only keys/buttons from this batch.
/// Successful batches already contain all releases; no key is held across calls.
struct ReleaseOnFailure(Vec<INPUT>);
impl Drop for ReleaseOnFailure {
    fn drop(&mut self) {
        if !self.0.is_empty() {
            unsafe {
                let _ = SendInput(&self.0, size_of::<INPUT>() as i32);
            }
        }
    }
}
fn send(inputs: &[INPUT], releases: Vec<INPUT>) -> Result<(), String> {
    let mut guard = ReleaseOnFailure(releases);
    if unsafe { SendInput(inputs, size_of::<INPUT>() as i32) } != inputs.len() as u32 {
        return Err("输入未被系统完整接受；已尝试释放本次按键，请检查目标权限和实际界面".into());
    }
    guard.0.clear();
    Ok(())
}
fn move_to(session: &InputSession, x: u32, y: u32) -> Result<(), String> {
    preflight(session)?;
    let point = point_for(session, x, y)?;
    check_cancel(&session.cancel)?;
    send(
        &[positioned_mouse_input(point, MOUSE_EVENT_FLAGS(0), 0)],
        Vec::new(),
    )
}

fn wait(session: &InputSession, duration: Duration) -> Result<(), String> {
    let start = Instant::now();
    while start.elapsed() < duration {
        check_cancel(&session.cancel)?;
        thread::sleep(
            duration
                .saturating_sub(start.elapsed())
                .min(Duration::from_millis(10)),
        );
    }
    check_cancel(&session.cancel)
}

pub(super) fn execute(session: &mut InputSession, action: &ToolAction) -> Result<String, String> {
    let _dpi = DpiScope::new()?;
    preflight(session)?;
    match action {
        ToolAction::MouseMove { x, y } => {
            move_to(session, *x, *y)?;
            Ok(format!(
                "已向目标窗口发送鼠标移动（{x}, {y}）；以实际界面为准"
            ))
        }
        ToolAction::MouseClick {
            x,
            y,
            button,
            count,
        } => {
            let (down, up) = match button {
                MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
                MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
                MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            };
            for index in 0..*count {
                preflight(session)?;
                let point = point_for(session, *x, *y)?;
                let release = mouse_input(up, 0, 0, 0);
                check_cancel(&session.cancel)?;
                send(
                    &[
                        positioned_mouse_input(point, down, 0),
                        positioned_mouse_input(point, up, 0),
                    ],
                    vec![release],
                )?;
                if index + 1 < *count {
                    wait(session, Duration::from_millis(65))?;
                }
            }
            Ok(format!(
                "系统已接受{count}次{}点击（{x}, {y}）；请核对应用是否完成操作",
                button.label()
            ))
        }
        ToolAction::MouseScroll { x, y, ticks } => {
            preflight(session)?;
            let point = point_for(session, *x, *y)?;
            check_cancel(&session.cancel)?;
            send(
                &[positioned_mouse_input(
                    point,
                    MOUSEEVENTF_WHEEL,
                    (*ticks * 120) as u32,
                )],
                Vec::new(),
            )?;
            Ok(format!("系统已接受滚动 {ticks} 格；以目标窗口实际响应为准"))
        }
        ToolAction::TypeText { text } => {
            let chars: Vec<char> = text.chars().collect();
            for chunk in chars.chunks(16) {
                preflight(session)?;
                let mut inputs = Vec::new();
                let mut releases = Vec::new();
                for ch in chunk {
                    let mut units = [0_u16; 2];
                    for &unit in ch.encode_utf16(&mut units).iter() {
                        inputs.push(unicode_input(unit, false));
                        inputs.push(unicode_input(unit, true));
                        releases.push(unicode_input(unit, true));
                    }
                }
                releases.reverse();
                send(&inputs, releases)?;
            }
            Ok(format!(
                "系统已接受 {} 字符的文字输入并释放按键；请核对实际输入位置和内容",
                chars.len()
            ))
        }
        ToolAction::KeyPress { key } => {
            let sequence = key_sequence(*key);
            let inputs: Vec<_> = sequence
                .iter()
                .map(|&(vk, up)| keyboard_input(vk, up))
                .collect();
            let releases = sequence
                .iter()
                .filter_map(|&(vk, up)| up.then(|| keyboard_input(vk, true)))
                .collect();
            send(&inputs, releases)?;
            Ok(format!(
                "系统已接受并释放 {}；以应用实际响应为准",
                key.label()
            ))
        }
        ToolAction::Wait { milliseconds } => {
            wait(session, Duration::from_millis(u64::from(*milliseconds)))?;
            preflight(session)?;
            Ok(format!("已等待 {milliseconds} 毫秒；未据此判断界面已就绪"))
        }
        _ => Err("此操作不属于桌面输入工具".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Construction only: these tests never call SendInput or any device API.
    #[test]
    fn click_event_itself_contains_approved_absolute_position() {
        let press = positioned_mouse_input((10_000, 20_000), MOUSEEVENTF_LEFTDOWN, 0);
        let release = positioned_mouse_input((10_000, 20_000), MOUSEEVENTF_LEFTUP, 0);
        let events = [press, release];
        let press = unsafe { events[0].Anonymous.mi };
        let release = unsafe { events[1].Anonymous.mi };
        assert_eq!((press.dx, press.dy), (10_000, 20_000));
        assert_eq!(
            press.dwFlags,
            MOUSEEVENTF_MOVE
                | MOUSEEVENTF_ABSOLUTE
                | MOUSEEVENTF_VIRTUALDESK
                | MOUSEEVENTF_LEFTDOWN
        );
        assert_eq!((release.dx, release.dy), (10_000, 20_000));
        assert_eq!(
            release.dwFlags,
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK | MOUSEEVENTF_LEFTUP
        );
    }

    #[test]
    fn wheel_event_itself_contains_approved_absolute_position_and_signed_delta() {
        let event = positioned_mouse_input((30_000, 40_000), MOUSEEVENTF_WHEEL, (-240_i32) as u32);
        let event = unsafe { event.Anonymous.mi };
        assert_eq!((event.dx, event.dy), (30_000, 40_000));
        assert_eq!(
            event.dwFlags,
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK | MOUSEEVENTF_WHEEL
        );
        assert_eq!(event.mouseData as i32, -240);
    }
}
