//! Read-only geometry for a separate Windows 11 taskbar overlay.
//! No taskbar child is created, reparented, invoked, or moved by this module.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PixelRect {
    fn valid(self) -> bool {
        self.right > self.left && self.bottom > self.top
    }

    fn intersection(self, other: Self) -> Option<Self> {
        let rect = Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        rect.valid().then_some(rect)
    }

    fn contains(self, other: Self) -> bool {
        self.valid()
            && other.valid()
            && other.left >= self.left
            && other.top >= self.top
            && other.right <= self.right
            && other.bottom <= self.bottom
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub summary: PixelRect,
    pub monitor: PixelRect,
    pub dpi: u32,
    pub taskbar: PixelRect,
    /// Numeric shell handle, never the overlay handle or a cross-thread COM object.
    pub hwnd: isize,
    pub process_id: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    Ready(Placement),
    Unsupported,
    TaskbarHidden,
    NoSpace,
    Unavailable,
}

fn pixels(dp: u32, dpi: u32) -> Option<i32> {
    if !(48..=768).contains(&dpi) {
        return None;
    }
    i32::try_from((u64::from(dp) * u64::from(dpi)).div_ceil(96)).ok()
}

/// Project every occupied element onto the taskbar's horizontal axis, with
/// clearance on both sides. Overlapping and touching controls form one block.
fn occupied_intervals(taskbar: PixelRect, occupied: &[PixelRect], margin: i32) -> Vec<(i32, i32)> {
    let mut intervals: Vec<_> = occupied
        .iter()
        .filter_map(|rect| rect.intersection(taskbar))
        .map(|rect| {
            (
                rect.left.saturating_sub(margin).max(taskbar.left),
                rect.right.saturating_add(margin).min(taskbar.right),
            )
        })
        .collect();
    intervals.sort_unstable();
    let mut merged: Vec<(i32, i32)> = Vec::with_capacity(intervals.len());
    for (left, right) in intervals {
        if let Some(previous) = merged.last_mut().filter(|previous| left <= previous.1) {
            previous.1 = previous.1.max(right);
        } else {
            merged.push((left, right));
        }
    }
    merged
}

fn choose_slot(taskbar: PixelRect, dpi: u32, occupied: &[PixelRect]) -> Option<PixelRect> {
    if !taskbar.valid() {
        return None;
    }
    let margin = pixels(8, dpi)?;
    let minimum = pixels(144, dpi)?;
    let desired = pixels(220, dpi)?;
    let height = pixels(32, dpi)?;
    let left = taskbar.left.checked_add(margin)?;
    let right = taskbar.right.checked_sub(margin)?;
    let available_height = i64::from(taskbar.bottom) - i64::from(taskbar.top);
    if i64::from(right) - i64::from(left) < i64::from(minimum)
        || available_height < i64::from(height) + 2 * i64::from(margin)
    {
        return None;
    }
    let mut gaps = Vec::new();
    let mut cursor = left;
    for (start, end) in occupied_intervals(taskbar, occupied, margin) {
        let start = start.clamp(left, right);
        let end = end.clamp(left, right);
        if start > cursor {
            gaps.push((cursor, start));
        }
        cursor = cursor.max(end);
    }
    if cursor < right {
        gaps.push((cursor, right));
    }
    let center_twice = i64::from(taskbar.left) + i64::from(taskbar.right);
    let (start, end) = gaps
        .into_iter()
        .filter(|(start, end)| i64::from(*end) - i64::from(*start) >= i64::from(minimum))
        .max_by_key(|(start, end)| {
            (
                i64::from(*end) - i64::from(*start),
                -(i64::from(*start) + i64::from(*end) - center_twice).abs(),
            )
        })?;
    let width = i64::from(desired).min(i64::from(end) - i64::from(start));
    let x = i64::from(start) + (i64::from(end) - i64::from(start) - width) / 2;
    let y = i64::from(taskbar.top) + (available_height - i64::from(height)) / 2;
    Some(PixelRect {
        left: i32::try_from(x).ok()?,
        top: i32::try_from(y).ok()?,
        right: i32::try_from(x + width).ok()?,
        bottom: i32::try_from(y + i64::from(height)).ok()?,
    })
}

/// Call on a dedicated worker: initializes and balances COM on that thread,
/// reads a bounded UI Automation tree, and returns physical screen pixels.
/// It does not reveal an automatically hidden taskbar. Unknown UIA state fails
/// closed rather than guessing where Start, widgets, or notification controls sit.
pub fn probe(monitor: PixelRect) -> Availability {
    #[cfg(windows)]
    return win::probe(monitor);
    #[cfg(not(windows))]
    {
        let _ = monitor;
        Availability::Unsupported
    }
}

/// Fast visibility/identity check for the native overlay's timer. This does not
/// traverse UIA or certify that the occupied controls have not changed; refresh
/// `probe` separately. The application's own overlay is ignored as an occluder.
pub fn is_visible(placement: &Placement) -> bool {
    #[cfg(windows)]
    return win::is_visible(placement);
    #[cfg(not(windows))]
    {
        let _ = placement;
        false
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::{
        sync::OnceLock,
        time::{Duration, Instant},
    };
    use windows::{
        core::Interface,
        Win32::{
            Foundation::{BOOL, E_POINTER, HWND, LPARAM, RECT},
            Graphics::{
                Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
                Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST},
            },
            System::{
                Com::{
                    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
                    COINIT_MULTITHREADED,
                },
                SystemInformation::OSVERSIONINFOW,
                Threading::GetCurrentProcessId,
            },
            UI::{
                Accessibility::*,
                HiDpi::{
                    GetDpiForWindow, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT,
                    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                },
                WindowsAndMessaging::*,
            },
        },
    };

    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(version: *mut OSVERSIONINFOW) -> i32;
    }

    struct Com;
    impl Com {
        fn new() -> Option<Self> {
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
                .is_ok()
                .then(|| Self)
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    struct Dpi(DPI_AWARENESS_CONTEXT);
    impl Dpi {
        fn new() -> Option<Self> {
            let previous =
                unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
            (!previous.0.is_null()).then(|| Self(previous))
        }
    }
    impl Drop for Dpi {
        fn drop(&mut self) {
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }

    fn supported() -> bool {
        static VALUE: OnceLock<bool> = OnceLock::new();
        *VALUE.get_or_init(|| {
            let mut version = OSVERSIONINFOW {
                dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
                ..Default::default()
            };
            (unsafe { RtlGetVersion(&mut version) }) >= 0
                && version.dwMajorVersion == 10
                && version.dwBuildNumber >= 22000
        })
    }

    fn rect(rect: RECT) -> PixelRect {
        PixelRect {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }

    fn window_rect(hwnd: HWND) -> Option<PixelRect> {
        let mut value = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut value) }.ok()?;
        Some(rect(value)).filter(|rect| rect.valid())
    }

    fn taskbar_class(hwnd: HWND) -> bool {
        let mut name = [0_u16; 80];
        let count = unsafe { GetClassNameW(hwnd, &mut name) };
        count > 0
            && matches!(
                String::from_utf16_lossy(&name[..count as usize]).as_str(),
                "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            )
    }

    fn window_monitor(hwnd: HWND) -> Option<PixelRect> {
        let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        let mut information = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe { GetMonitorInfoW(monitor, &mut information) }
            .as_bool()
            .then(|| rect(information.rcMonitor))
    }

    fn process_id(hwnd: HWND) -> u32 {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        pid
    }

    fn state(hwnd: HWND, monitor: PixelRect) -> Result<(PixelRect, u32, u32), Availability> {
        if !unsafe { IsWindow(hwnd) }.as_bool()
            || !taskbar_class(hwnd)
            || window_monitor(hwnd) != Some(monitor)
        {
            return Err(Availability::Unavailable);
        }
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
            return Err(Availability::TaskbarHidden);
        }
        let taskbar = window_rect(hwnd).ok_or(Availability::Unavailable)?;
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let minimum_height = pixels(32, dpi).ok_or(Availability::Unavailable)?;
        if !monitor.contains(taskbar)
            || i64::from(taskbar.bottom) - i64::from(taskbar.top) < i64::from(minimum_height)
        {
            return Err(Availability::TaskbarHidden);
        }
        if taskbar.left != monitor.left
            || taskbar.right != monitor.right
            || taskbar.bottom != monitor.bottom
        {
            return Err(Availability::Unsupported);
        }
        let pid = process_id(hwnd);
        if pid == 0 {
            return Err(Availability::Unavailable);
        }
        Ok((taskbar, dpi, pid))
    }

    fn find_taskbar(monitor: PixelRect) -> Option<HWND> {
        unsafe extern "system" fn collect(hwnd: HWND, parameter: LPARAM) -> BOOL {
            let list = &mut *(parameter.0 as *mut Vec<HWND>);
            if taskbar_class(hwnd) {
                list.push(hwnd);
            }
            true.into()
        }
        let mut windows = Vec::new();
        unsafe {
            EnumWindows(
                Some(collect),
                LPARAM(&mut windows as *mut Vec<HWND> as isize),
            )
        }
        .ok()?;
        let mut matching = windows
            .into_iter()
            .filter(|hwnd| window_monitor(*hwnd) == Some(monitor));
        let candidate = matching.next()?;
        // Explorer replacement or an ambiguous monitor association is not stable geometry.
        matching.next().is_none().then_some(candidate)
    }

    fn optional_element(
        result: windows::core::Result<IUIAutomationElement>,
    ) -> Result<Option<IUIAutomationElement>, ()> {
        match result {
            Ok(element) => Ok(Some(element)),
            // UIA returns a null interface at the end of a tree; windows-rs maps it to E_POINTER.
            Err(error) if error.code() == E_POINTER => Ok(None),
            Err(_) => Err(()),
        }
    }

    fn interactive_pattern(element: &IUIAutomationElement) -> Result<bool, ()> {
        for property in [
            UIA_IsInvokePatternAvailablePropertyId,
            UIA_IsTogglePatternAvailablePropertyId,
            UIA_IsExpandCollapsePatternAvailablePropertyId,
            UIA_IsSelectionItemPatternAvailablePropertyId,
            UIA_IsValuePatternAvailablePropertyId,
            UIA_IsRangeValuePatternAvailablePropertyId,
        ] {
            let value = unsafe { element.GetCurrentPropertyValue(property) }.map_err(|_| ())?;
            if bool::try_from(&value).map_err(|_| ())? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn occupied(hwnd: HWND, taskbar: PixelRect) -> Result<Vec<PixelRect>, ()> {
        let started = Instant::now();
        let automation2: IUIAutomation2 =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }
                .map_err(|_| ())?;
        unsafe {
            automation2.SetConnectionTimeout(500).map_err(|_| ())?;
            automation2.SetTransactionTimeout(500).map_err(|_| ())?;
        }
        let automation: IUIAutomation = automation2.cast().map_err(|_| ())?;
        let root = unsafe { automation.ElementFromHandle(hwnd) }.map_err(|_| ())?;
        if unsafe { root.CurrentIsOffscreen() }
            .map_err(|_| ())?
            .as_bool()
            || !rect(unsafe { root.CurrentBoundingRectangle() }.map_err(|_| ())?).contains(taskbar)
        {
            return Err(());
        }
        let condition = unsafe { automation.CreateTrueCondition() }.map_err(|_| ())?;
        let elements =
            unsafe { root.FindAll(TreeScope_Descendants, &condition) }.map_err(|_| ())?;
        let count = unsafe { elements.Length() }.map_err(|_| ())?;
        if !(1..=512).contains(&count) {
            return Err(());
        }
        let walker = unsafe { automation.RawViewWalker() }.map_err(|_| ())?;
        let mut result = Vec::new();
        for index in 0..count {
            if started.elapsed() > Duration::from_millis(1200) {
                return Err(());
            }
            let element = unsafe { elements.GetElement(index) }.map_err(|_| ())?;
            if unsafe { element.CurrentIsOffscreen() }
                .map_err(|_| ())?
                .as_bool()
            {
                continue;
            }
            let bounds = rect(unsafe { element.CurrentBoundingRectangle() }.map_err(|_| ())?);
            if bounds.right < bounds.left || bounds.bottom < bounds.top {
                return Err(());
            }
            let Some(bounds) = bounds.intersection(taskbar) else {
                continue;
            };
            let kind = unsafe { element.CurrentControlType() }.map_err(|_| ())?;
            if !(UIA_ButtonControlTypeId.0..=UIA_AppBarControlTypeId.0).contains(&kind.0) {
                return Err(());
            }
            let focusable = unsafe { element.CurrentIsKeyboardFocusable() }
                .map_err(|_| ())?
                .as_bool();
            let structural = [
                UIA_PaneControlTypeId,
                UIA_WindowControlTypeId,
                UIA_GroupControlTypeId,
                UIA_CustomControlTypeId,
                UIA_ToolBarControlTypeId,
                UIA_ListControlTypeId,
                UIA_TabControlTypeId,
                UIA_MenuControlTypeId,
                UIA_AppBarControlTypeId,
            ]
            .contains(&kind);
            let interactive = focusable || structural && interactive_pattern(&element)?;
            let has_children = if structural && !interactive {
                optional_element(unsafe { walker.GetFirstChildElement(&element) })?.is_some()
            } else {
                false
            };
            if interactive || !structural || !has_children {
                result.push(bounds);
            }
        }
        // A missing provider is not evidence that the whole taskbar is empty.
        if result.is_empty() {
            Err(())
        } else {
            Ok(result)
        }
    }

    fn unobscured(placement: &Placement) -> bool {
        let shell = HWND(placement.hwnd as *mut _);
        let own_process = unsafe { GetCurrentProcessId() };
        let started = Instant::now();
        let Ok(mut current) = (unsafe { GetTopWindow(None) }) else {
            return false;
        };
        for _ in 0..512 {
            if started.elapsed() > Duration::from_millis(80) {
                return false;
            }
            if current == shell {
                return true;
            }
            if unsafe { IsWindowVisible(current) }.as_bool()
                && !unsafe { IsIconic(current) }.as_bool()
                && process_id(current) != own_process
            {
                let Some(bounds) = window_rect(current) else {
                    return false;
                };
                if bounds.intersection(placement.summary).is_some() {
                    let mut cloaked = 0_u32;
                    if unsafe {
                        DwmGetWindowAttribute(
                            current,
                            DWMWA_CLOAKED,
                            &mut cloaked as *mut u32 as *mut _,
                            std::mem::size_of::<u32>() as u32,
                        )
                    }
                    .is_err()
                        || cloaked == 0
                    {
                        return false;
                    }
                }
            }
            let Ok(next) = (unsafe { GetWindow(current, GW_HWNDNEXT) }) else {
                return false;
            };
            if next == current {
                return false;
            }
            current = next;
        }
        false
    }

    pub(super) fn is_visible(placement: &Placement) -> bool {
        let Some(_dpi) = Dpi::new() else { return false };
        if placement.hwnd == 0
            || placement.process_id == 0
            || !placement.taskbar.contains(placement.summary)
        {
            return false;
        }
        let hwnd = HWND(placement.hwnd as *mut _);
        state(hwnd, placement.monitor).is_ok_and(|(taskbar, dpi, pid)| {
            taskbar == placement.taskbar && dpi == placement.dpi && pid == placement.process_id
        }) && unobscured(placement)
    }

    pub(super) fn probe(monitor: PixelRect) -> Availability {
        if !supported() {
            return Availability::Unsupported;
        }
        if !monitor.valid() {
            return Availability::Unavailable;
        }
        let Some(_dpi) = Dpi::new() else {
            return Availability::Unavailable;
        };
        let Some(hwnd) = find_taskbar(monitor) else {
            return Availability::Unavailable;
        };
        let (taskbar, dpi, process_id) = match state(hwnd, monitor) {
            Ok(state) => state,
            Err(reason) => return reason,
        };
        let Some(_com) = Com::new() else {
            return Availability::Unavailable;
        };
        let Ok(occupied) = occupied(hwnd, taskbar) else {
            return Availability::Unavailable;
        };
        let Some(summary) = choose_slot(taskbar, dpi, &occupied) else {
            return Availability::NoSpace;
        };
        let placement = Placement {
            summary,
            monitor,
            dpi,
            taskbar,
            hwnd: hwnd.0 as isize,
            process_id,
        };
        if !is_visible(&placement) {
            return Availability::TaskbarHidden;
        }
        Availability::Ready(placement)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(left: i32, width: i32, dpi: u32) -> PixelRect {
        PixelRect {
            left,
            top: 100,
            right: left + width,
            bottom: 100 + pixels(48, dpi).unwrap(),
        }
    }

    #[test]
    fn overlapping_and_touching_occupied_controls_merge_with_clearance() {
        let taskbar = bar(0, 1000, 96);
        let items = [
            PixelRect {
                left: 180,
                top: 110,
                right: 220,
                bottom: 140,
            },
            PixelRect {
                left: 100,
                top: 110,
                right: 190,
                bottom: 140,
            },
            PixelRect {
                left: 236,
                top: 110,
                right: 250,
                bottom: 140,
            },
            PixelRect {
                left: 600,
                top: 0,
                right: 800,
                bottom: 90,
            },
        ];
        assert_eq!(occupied_intervals(taskbar, &items, 8), vec![(92, 258)]);
        let slot = choose_slot(taskbar, 96, &items).unwrap();
        assert_eq!(slot.right - slot.left, 220);
        assert!(slot.left >= 258 && slot.right <= 992);
    }

    #[test]
    fn negative_monitor_coordinates_keep_the_slot_inside_its_own_gap() {
        let taskbar = PixelRect {
            left: -1920,
            top: -48,
            right: 0,
            bottom: 0,
        };
        let occupied = [
            PixelRect {
                left: -1920,
                top: -48,
                right: -1660,
                bottom: 0,
            },
            PixelRect {
                left: -1000,
                top: -48,
                right: 0,
                bottom: 0,
            },
        ];
        let slot = choose_slot(taskbar, 96, &occupied).unwrap();
        assert_eq!(
            slot,
            PixelRect {
                left: -1440,
                top: -40,
                right: -1220,
                bottom: -8
            }
        );
    }

    #[test]
    fn physical_dpi_scales_size_and_eight_dp_margins_without_root_zoom() {
        for dpi in [120, 144, 192] {
            let taskbar = bar(0, 3000, dpi);
            let slot = choose_slot(taskbar, dpi, &[]).unwrap();
            assert_eq!(slot.right - slot.left, pixels(220, dpi).unwrap());
            assert_eq!(slot.bottom - slot.top, pixels(32, dpi).unwrap());
            assert_eq!(slot.top - taskbar.top, pixels(8, dpi).unwrap());
            assert_eq!(taskbar.bottom - slot.bottom, pixels(8, dpi).unwrap());
        }
    }

    #[test]
    fn no_space_is_not_replaced_with_a_rectangle_covering_controls() {
        let taskbar = bar(0, 500, 96);
        assert!(choose_slot(taskbar, 96, &[taskbar]).is_none());
        let occupied = [PixelRect {
            left: 160,
            ..taskbar
        }];
        // 8 px outer margin and 8 px control clearance leave exactly 144 px.
        let slot = choose_slot(taskbar, 96, &occupied).unwrap();
        assert_eq!((slot.left, slot.right), (8, 152));
        let occupied = [PixelRect {
            left: 159,
            ..taskbar
        }];
        assert!(choose_slot(taskbar, 96, &occupied).is_none());
    }

    #[test]
    fn invalid_bounds_short_bars_and_unusable_dpi_fail_closed() {
        let taskbar = bar(0, 500, 96);
        assert!(choose_slot(
            PixelRect {
                bottom: 0,
                ..taskbar
            },
            96,
            &[]
        )
        .is_none());
        assert!(choose_slot(
            PixelRect {
                bottom: 147,
                ..taskbar
            },
            96,
            &[]
        )
        .is_none());
        assert!(choose_slot(taskbar, 0, &[]).is_none());
        assert!(choose_slot(
            PixelRect {
                left: i32::MAX - 2,
                right: i32::MAX,
                ..taskbar
            },
            96,
            &[]
        )
        .is_none());
        assert!(choose_slot(
            taskbar,
            96,
            &[PixelRect {
                left: 30,
                top: 110,
                right: 20,
                bottom: 120
            }]
        )
        .is_some());
    }

    #[cfg(not(windows))]
    #[test]
    fn unsupported_platform_never_claims_a_taskbar() {
        assert_eq!(probe(bar(0, 1920, 96)), Availability::Unsupported);
    }
}
