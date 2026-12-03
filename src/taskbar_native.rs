//! A small, independent taskbar overlay. Explorer is only observed, never parented or modified.
#![cfg(windows)]

use crate::{taskbar_geometry::{self, Availability, PixelRect, Placement}, taskbar_music::{self, Action, Snapshot}};
use eframe::egui;
use std::{ffi::c_void, sync::{atomic::{AtomicBool, AtomicIsize, Ordering}, mpsc::{self, Receiver, SyncSender}, Arc, Mutex, OnceLock}, thread, time::{Duration, Instant}};
use windows::{core::w, Win32::{Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM}, Graphics::Gdi::*, System::LibraryLoader::GetModuleHandleW, UI::{Controls::WM_MOUSELEAVE, HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2}, Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TRACKMOUSEEVENT, TME_LEAVE}, WindowsAndMessaging::*}}};

const UPDATE: u32 = WM_APP + 71;
const PROBE_READY: u32 = WM_APP + 72;
const CHECK_TIMER: usize = 1;
const HOVER_TIMER: usize = 2;
const PROBE_INTERVAL: Duration = Duration::from_secs(1);
const MAX_PLACEMENT_AGE: Duration = Duration::from_secs(2);

#[derive(Clone, Debug)]
pub struct Event { pub action: Action, pub source: String, pub title: String }

struct Shared {
    latest: Mutex<Option<Snapshot>>,
    status: Mutex<Availability>,
    stopped: AtomicBool,
    hwnd: AtomicIsize,
    ctx: egui::Context,
}
impl Shared {
    fn wake(&self, message: u32) {
        let raw = self.hwnd.load(Ordering::Acquire);
        if raw != 0 { unsafe { let _ = PostMessageW(HWND(raw as *mut c_void), message, WPARAM(0), LPARAM(0)); } }
    }
    fn status(&self, next: Availability) {
        let mut current = self.status.lock().unwrap_or_else(|e| e.into_inner());
        let changed = !same_availability(&current, &next);
        *current = next;
        drop(current);
        if changed { self.ctx.request_repaint_of(egui::ViewportId::ROOT); }
    }
}

/// Updates overwrite one latest-value slot. Neither UI Automation nor window destruction runs on ROOT.
pub struct Service { shared: Arc<Shared>, events: Receiver<Event> }
impl Service {
    pub fn start(ctx: egui::Context) -> Self {
        let shared = Arc::new(Shared { latest: Mutex::new(None), status: Mutex::new(Availability::Unavailable), stopped: AtomicBool::new(false), hwnd: AtomicIsize::new(0), ctx });
        let (events, received) = mpsc::sync_channel(16);
        let state = shared.clone();
        let _ = thread::Builder::new().name("daozai-taskbar-window".into()).spawn(move || run(state, events));
        Self { shared, events: received }
    }
    pub fn update(&self, snapshot: Snapshot) {
        let mut latest = self.shared.latest.lock().unwrap_or_else(|e| e.into_inner());
        if latest.as_ref() == Some(&snapshot) { return; }
        *latest = Some(snapshot);
        drop(latest);
        self.shared.wake(UPDATE);
    }
    pub fn status(&self) -> Availability { self.shared.status.lock().unwrap_or_else(|e| e.into_inner()).clone() }
    pub fn try_recv(&self) -> Option<Event> { self.events.try_recv().ok() }
}
impl Drop for Service {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Release);
        self.shared.wake(UPDATE);
    }
}

fn same_rect(a: &PixelRect, b: &PixelRect) -> bool {
    (a.left, a.top, a.right, a.bottom) == (b.left, b.top, b.right, b.bottom)
}
fn same_placement(a: &Placement, b: &Placement) -> bool {
    same_rect(&a.summary, &b.summary) && same_rect(&a.monitor, &b.monitor)
        && a.dpi == b.dpi && a.hwnd == b.hwnd && a.process_id == b.process_id
        && same_rect(&a.taskbar, &b.taskbar)
}
fn same_availability(a: &Availability, b: &Availability) -> bool {
    match (a, b) {
        (Availability::Ready(a), Availability::Ready(b)) => same_placement(a, b),
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

struct ProbeRequest { monitor: PixelRect, at: Instant, generation: u64 }
struct ProbeResult { request: ProbeRequest, result: Availability }

#[derive(Clone)]
struct Press { action: Action, source: String, title: String }
#[derive(Clone)]
struct View {
    snapshot: Option<Snapshot>, size: (i32, i32), dpi: u32, font: HFONT,
    shown: bool, controls: bool, hover_since: Option<Instant>, hovered: Option<Action>, pressed: Option<Press>,
}
impl Default for View {
    fn default() -> Self { Self { snapshot: None, size: (0, 0), dpi: 96, font: HFONT::default(), shown: false, controls: false, hover_since: None, hovered: None, pressed: None } }
}
impl View {
    fn hit(&self, x: i32, y: i32) -> Option<Action> {
        if !self.shown { return None; }
        let scale = self.dpi.max(1) as f32 / 96.0;
        taskbar_music::hit(self.size.0 as f32 / scale, self.size.1 as f32 / scale, x as f32 / scale, y as f32 / scale, self.controls)
    }
    fn clear_input(&mut self) {
        self.controls = false; self.hover_since = None; self.hovered = None; self.pressed = None;
    }
}
struct WindowContext {
    shared: Arc<Shared>, view: Mutex<View>, events: SyncSender<Event>,
    taskbar_created: u32, geometry_changed: AtomicBool,
}

struct Controller {
    hwnd: HWND, context: Box<WindowContext>, probe_tx: SyncSender<ProbeRequest>, results: Receiver<ProbeResult>,
    pending: bool, generation: u64, last_probe: Option<Instant>, monitor: Option<PixelRect>,
    placement: Option<(Placement, Instant)>, applied: Option<Placement>, affinity: Option<bool>, font: HFONT,
}
impl Controller {
    fn hide(&mut self) {
        let mut view = self.context.view.lock().unwrap_or_else(|e| e.into_inner());
        let shown = view.shown;
        view.shown = false; view.clear_input();
        drop(view);
        unsafe {
            let _ = KillTimer(self.hwnd, HOVER_TIMER);
            if shown { let _ = ReleaseCapture(); let _ = ShowWindow(self.hwnd, SW_HIDE); }
        }
    }
    fn invalidate_geometry(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.placement = None; self.applied = None; self.last_probe = None;
        self.hide();
        self.context.shared.status(Availability::Unavailable);
    }
    fn tick(&mut self, geometry_changed: bool) {
        if self.context.shared.stopped.load(Ordering::Acquire) {
            unsafe { let _ = DestroyWindow(self.hwnd); }
            return;
        }
        let sent_change = self.context.geometry_changed.swap(false, Ordering::AcqRel);
        if geometry_changed || sent_change { self.invalidate_geometry(); }
        let latest = self.context.shared.latest.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(snapshot) = latest else { self.hide(); return; };
        let mut view = self.context.view.lock().unwrap_or_else(|e| e.into_inner());
        let changed = view.snapshot.as_ref() != Some(&snapshot);
        let became_hidden = view.snapshot.as_ref().is_some_and(|old| old.visible && old.monitor.is_some())
            && (!snapshot.visible || snapshot.monitor.is_none());
        if view.snapshot.as_ref().is_some_and(|old| old.source != snapshot.source || old.title != snapshot.title) { view.clear_input(); }
        view.snapshot = Some(snapshot.clone());
        if view.hover_since.is_some_and(|at| at.elapsed() >= taskbar_music::HOVER_DELAY) && view.pressed.is_none() { view.controls = true; }
        drop(view);

        // This path never waits for the probe thread, including while its UIA call is outstanding.
        if !snapshot.visible || snapshot.monitor.is_none() {
            if became_hidden { self.generation = self.generation.wrapping_add(1); self.last_probe = None; }
            self.hide(); self.placement = None; self.applied = None;
            self.context.shared.status(Availability::Unavailable);
            while self.results.try_recv().is_ok() { self.pending = false; }
            return;
        }
        let monitor = snapshot.monitor.unwrap();
        if self.monitor.as_ref().is_none_or(|old| !same_rect(old, &monitor)) {
            self.monitor = Some(monitor);
            self.invalidate_geometry();
        }
        while let Ok(result) = self.results.try_recv() {
            self.pending = false;
            if result.request.generation != self.generation || !same_rect(&result.request.monitor, &monitor)
                || result.request.at.elapsed() >= MAX_PLACEMENT_AGE { continue; }
            match result.result {
                Availability::Ready(placement) => self.placement = Some((placement, result.request.at)),
                status => { self.placement = None; self.hide(); self.context.shared.status(status); }
            }
        }
        if !self.pending && self.last_probe.is_none_or(|at| at.elapsed() >= PROBE_INTERVAL) {
            let at = Instant::now();
            self.last_probe = Some(at);
            self.pending = self.probe_tx.try_send(ProbeRequest { monitor, at, generation: self.generation }).is_ok();
        }
        if self.placement.as_ref().is_some_and(|(_, at)| at.elapsed() >= MAX_PLACEMENT_AGE) {
            self.placement = None;
            self.context.shared.status(Availability::Unavailable);
        }
        let Some((placement, _)) = self.placement.clone() else { self.hide(); return; };
        if !taskbar_geometry::is_visible(&placement) {
            self.hide(); self.context.shared.status(Availability::TaskbarHidden); return;
        }
        if !self.apply(&placement, &snapshot) {
            self.hide(); self.context.shared.status(Availability::Unavailable); return;
        }
        self.context.shared.status(Availability::Ready(placement));
        if changed { unsafe { let _ = InvalidateRect(self.hwnd, None, false); } }
    }
    fn apply(&mut self, placement: &Placement, snapshot: &Snapshot) -> bool {
        let changed = self.applied.as_ref().is_none_or(|old| !same_placement(old, placement));
        if changed {
            let r = &placement.summary;
            let (width, height) = (r.right - r.left, r.bottom - r.top);
            if width <= 0 || height <= 0 || placement.dpi == 0 { return false; }
            unsafe {
                if SetWindowPos(self.hwnd, HWND_TOPMOST, r.left, r.top, width, height, SWP_NOACTIVATE | SWP_NOOWNERZORDER).is_err() { return false; }
                let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, height, height);
                if region.0.is_null() { return false; }
                if SetWindowRgn(self.hwnd, region, true) == 0 { let _ = DeleteObject(region); return false; }
                let font = CreateFontW(-((11.0 * placement.dpi as f32 / 96.0).round() as i32), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, w!("Segoe UI"));
                if font.0.is_null() { return false; }
                let old = self.font; self.font = font;
                {
                    let mut view = self.context.view.lock().unwrap_or_else(|e| e.into_inner());
                    view.size = (width, height); view.dpi = placement.dpi; view.font = font;
                }
                if !old.0.is_null() { let _ = DeleteObject(old); }
            }
            self.applied = Some(placement.clone());
        } else {
            // Explorer can raise its taskbar on activation. Only reassert our z-order
            // after the caller has confirmed the slot is not covered by another surface.
            if unsafe { SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER) }.is_err() { return false; }
        }
        if self.affinity != Some(snapshot.exclude_from_capture) {
            let affinity = if snapshot.exclude_from_capture { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
            if unsafe { SetWindowDisplayAffinity(self.hwnd, affinity) }.is_err() {
                // Never show a newly unprotected window while capture exclusion was requested.
                self.affinity = None;
                return false;
            }
            self.affinity = Some(snapshot.exclude_from_capture);
        }
        let mut view = self.context.view.lock().unwrap_or_else(|e| e.into_inner());
        let show = !view.shown;
        view.shown = true;
        drop(view);
        if show || changed {
            unsafe { let _ = InvalidateRect(self.hwnd, None, false); let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE); }
        }
        true
    }
}
impl Drop for Controller {
    fn drop(&mut self) {
        if !self.font.0.is_null() { unsafe { let _ = DeleteObject(self.font); } }
    }
}

fn run(shared: Arc<Shared>, events: SyncSender<Event>) {
    if shared.stopped.load(Ordering::Acquire) { return; }
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let Ok(module) = GetModuleHandleW(None) else { return; };
        static REGISTERED: OnceLock<bool> = OnceLock::new();
        if !*REGISTERED.get_or_init(|| {
            let class = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: module.into(), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), lpszClassName: w!("DaozaiTaskbarMusic"), ..Default::default() };
            RegisterClassW(&class) != 0
        }) { return; }
        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        let context = Box::new(WindowContext { shared: shared.clone(), view: Mutex::new(View::default()), events, taskbar_created, geometry_changed: AtomicBool::new(false) });
        let Ok(hwnd) = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("DaozaiTaskbarMusic"), w!(""), WS_POPUP, 0, 0, 1, 1, None, None, module, Some((&*context as *const WindowContext).cast())) else { return; };
        shared.hwnd.store(hwnd.0 as isize, Ordering::Release);
        let (requests, pending) = mpsc::sync_channel::<ProbeRequest>(1);
        let (completed, results) = mpsc::channel();
        let probe_shared = shared.clone();
        let _ = thread::Builder::new().name("daozai-taskbar-probe".into()).spawn(move || {
            while let Ok(request) = pending.recv() {
                if probe_shared.stopped.load(Ordering::Acquire) { break; }
                let result = taskbar_geometry::probe(request.monitor);
                if probe_shared.stopped.load(Ordering::Acquire) { break; }
                if completed.send(ProbeResult { request, result }).is_err() { break; }
                probe_shared.wake(PROBE_READY);
            }
        });
        let mut controller = Controller { hwnd, context, probe_tx: requests, results, pending: false, generation: 0, last_probe: None, monitor: None, placement: None, applied: None, affinity: None, font: HFONT::default() };
        SetTimer(hwnd, CHECK_TIMER, 100, None);
        controller.tick(false);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let changed = message.message == WM_DPICHANGED || message.message == WM_DISPLAYCHANGE
                || message.message == WM_SETTINGCHANGE || taskbar_created != 0 && message.message == taskbar_created;
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
            if !IsWindow(hwnd).as_bool() { break; }
            controller.tick(changed);
        }
        shared.hwnd.store(0, Ordering::Release);
        let _ = KillTimer(hwnd, CHECK_TIMER);
        let _ = KillTimer(hwnd, HOVER_TIMER);
        if IsWindow(hwnd).as_bool() { let _ = DestroyWindow(hwnd); }
        // Controller owns the callback context until DestroyWindow has finished WM_NCDESTROY.
        drop(controller);
        shared.status(Availability::Unavailable);
    }
}

fn client_point(lp: LPARAM) -> (i32, i32) {
    ((lp.0 as u16 as i16) as i32, ((lp.0 >> 16) as u16 as i16) as i32)
}
unsafe extern "system" fn wndproc(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lp.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        return LRESULT(1);
    }
    let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const WindowContext;
    if pointer.is_null() { return DefWindowProcW(hwnd, message, wp, lp); }
    let context = &*pointer;
    // Broadcast/DPI notifications can be sent synchronously and never appear as a retrieved MSG.
    if matches!(message, WM_DPICHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE)
        || context.taskbar_created != 0 && message == context.taskbar_created
    {
        context.geometry_changed.store(true, Ordering::Release);
        context.shared.wake(UPDATE);
    }
    match message {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => { paint(hwnd, context); LRESULT(0) }
        WM_MOUSEMOVE => {
            let (x, y) = client_point(lp);
            let mut view = context.view.lock().unwrap_or_else(|e| e.into_inner());
            let first = view.hover_since.is_none() && view.shown;
            if first { view.hover_since = Some(Instant::now()); }
            let hit = view.hit(x, y);
            let changed = hit != view.hovered;
            view.hovered = hit;
            drop(view);
            if first {
                let mut tracking = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, ..Default::default() };
                let _ = TrackMouseEvent(&mut tracking);
                SetTimer(hwnd, HOVER_TIMER, taskbar_music::HOVER_DELAY.as_millis() as u32, None);
            }
            if changed { let _ = InvalidateRect(hwnd, None, false); }
            LRESULT(0)
        }
        WM_MOUSELEAVE | WM_CANCELMODE => {
            context.view.lock().unwrap_or_else(|e| e.into_inner()).clear_input();
            let _ = KillTimer(hwnd, HOVER_TIMER);
            let _ = ReleaseCapture();
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            context.view.lock().unwrap_or_else(|e| e.into_inner()).pressed = None;
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = client_point(lp);
            let mut view = context.view.lock().unwrap_or_else(|e| e.into_inner());
            view.pressed = view.hit(x, y).zip(view.snapshot.as_ref()).map(|(action, snapshot)| Press { action, source: snapshot.source.clone(), title: snapshot.title.clone() });
            let capture = view.pressed.is_some();
            drop(view);
            if capture { SetCapture(hwnd); let _ = InvalidateRect(hwnd, None, false); }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = client_point(lp);
            let mut view = context.view.lock().unwrap_or_else(|e| e.into_inner());
            let event = view.pressed.take().filter(|press| {
                view.hit(x, y) == Some(press.action) && view.snapshot.as_ref().is_some_and(|snapshot| snapshot.source == press.source && snapshot.title == press.title)
            }).map(|press| Event { action: press.action, source: press.source, title: press.title });
            drop(view);
            let _ = ReleaseCapture();
            let _ = InvalidateRect(hwnd, None, false);
            if let Some(event) = event {
                if context.events.try_send(event).is_ok() { context.shared.ctx.request_repaint_of(egui::ViewportId::ROOT); }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wp.0 == HOVER_TIMER {
                let _ = KillTimer(hwnd, HOVER_TIMER);
                let mut view = context.view.lock().unwrap_or_else(|e| e.into_inner());
                if view.shown && view.hover_since.is_some() && view.pressed.is_none() { view.controls = true; }
                drop(view);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_DPICHANGED | UPDATE | PROBE_READY => LRESULT(0),
        WM_CLOSE => { let _ = DestroyWindow(hwnd); LRESULT(0) }
        WM_DESTROY => { context.shared.hwnd.store(0, Ordering::Release); PostQuitMessage(0); LRESULT(0) }
        WM_NCDESTROY => { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0); DefWindowProcW(hwnd, message, wp, lp) }
        _ => DefWindowProcW(hwnd, message, wp, lp),
    }
}

fn color([r, g, b]: [u8; 3]) -> COLORREF { COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16) }
unsafe fn fill(dc: HDC, rect: &RECT, rgb: [u8; 3]) {
    let brush = CreateSolidBrush(color(rgb));
    if !brush.0.is_null() { FillRect(dc, rect, brush); let _ = DeleteObject(brush); }
}
unsafe fn label(dc: HDC, text: &str, mut rect: RECT, rgb: [u8; 3]) {
    if rect.right <= rect.left || rect.bottom <= rect.top { return; }
    SetTextColor(dc, color(rgb));
    let text: String = text.chars().take(512).map(|c| if c.is_control() { ' ' } else { c }).collect();
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    DrawTextW(dc, &mut wide, &mut rect, DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX);
}
unsafe fn transport(dc: HDC, action: Action, cx: i32, cy: i32, unit: i32, playing: bool, foreground: [u8; 3]) {
    let brush = CreateSolidBrush(color(foreground));
    if brush.0.is_null() { return; }
    let old_brush = SelectObject(dc, brush);
    let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
    let triangle = |points: &[POINT]| { let _ = Polygon(dc, points); };
    match action {
        Action::Toggle if playing => {
            fill(dc, &RECT { left: cx - unit, top: cy - unit, right: cx - unit / 3, bottom: cy + unit }, foreground);
            fill(dc, &RECT { left: cx + unit / 3, top: cy - unit, right: cx + unit, bottom: cy + unit }, foreground);
        }
        Action::Previous | Action::Next => {
            let direction = if action == Action::Previous { -1 } else { 1 };
            triangle(&[POINT { x: cx + direction * unit, y: cy }, POINT { x: cx - direction * unit, y: cy - unit }, POINT { x: cx - direction * unit, y: cy + unit }]);
            let x = cx + direction * (unit + unit / 2);
            fill(dc, &RECT { left: x - (unit / 4).max(1), top: cy - unit, right: x + (unit / 4).max(1), bottom: cy + unit }, foreground);
        }
        _ => triangle(&[POINT { x: cx + unit, y: cy }, POINT { x: cx - unit, y: cy - unit }, POINT { x: cx - unit, y: cy + unit }]),
    }
    SelectObject(dc, old_pen); SelectObject(dc, old_brush); let _ = DeleteObject(brush);
}
unsafe fn paint(hwnd: HWND, context: &WindowContext) {
    let view = context.view.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    if dc.0.is_null() { let _ = EndPaint(hwnd, &ps); return; }
    if let Some(snapshot) = &view.snapshot {
        let (width, height) = view.size;
        let scale = view.dpi.max(1) as f32 / 96.0;
        let px = |n: f32| (n * scale).round() as i32;
        let background = if snapshot.dark { [29, 32, 39] } else { [246, 247, 250] };
        let foreground = if snapshot.dark { [240, 242, 247] } else { [28, 32, 39] };
        let secondary = if snapshot.dark { [170, 176, 188] } else { [92, 99, 113] };
        let hover = if snapshot.dark { [52, 58, 70] } else { [222, 228, 238] };
        fill(dc, &RECT { left: 0, top: 0, right: width, bottom: height }, background);
        SetBkMode(dc, TRANSPARENT);
        let old_font = if view.font.0.is_null() { None } else { Some(SelectObject(dc, view.font)) };
        if view.controls {
            let button = taskbar_music::control_width(width as f32 / scale, height as f32 / scale) * scale;
            for (index, action) in [Action::Previous, Action::Toggle, Action::Next].into_iter().enumerate() {
                let left = (button * index as f32).round() as i32;
                let right = (button * (index + 1) as f32).round() as i32;
                if view.hovered == Some(action) || view.pressed.as_ref().is_some_and(|press| press.action == action) {
                    fill(dc, &RECT { left, top: 0, right, bottom: height }, hover);
                }
                transport(dc, action, (left + right) / 2, height / 2, px(4.0).max(2), snapshot.playing, foreground);
            }
            let left = (button * 3.0).round() as i32 + px(7.0);
            label(dc, crate::tr!("详情", "Details"), RECT { left, top: 0, right: width - px(7.0), bottom: height / 2 }, foreground);
            label(dc, &snapshot.title, RECT { left, top: height / 2, right: width - px(7.0), bottom: height }, secondary);
        } else {
            let (primary, secondary_text) = taskbar_music::text(snapshot);
            label(dc, primary, RECT { left: px(10.0), top: 0, right: width - px(9.0), bottom: height / 2 }, foreground);
            label(dc, &secondary_text, RECT { left: px(10.0), top: height / 2, right: width - px(9.0), bottom: height }, secondary);
        }
        if let Some(accent) = snapshot.accent {
            fill(dc, &RECT { left: px(3.0), top: px(10.0), right: px(5.0), bottom: height - px(10.0) }, accent);
        }
        if let Some(old) = old_font { SelectObject(dc, old); }
    }
    let _ = EndPaint(hwnd, &ps);
}
