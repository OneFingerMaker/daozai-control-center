//! 控制中心复用现有面板与导航，不改变原页面编号、排序或插件身份。
use crate::{app::{App, Cmd, Env, PW}, paint::{self, Card, H}, system_capture::Kind, theme::{self, W}};
use eframe::egui::{self, Color32};

pub(crate) const HEIGHT: f32 = 230.0;
const TRACK_X: f32 = 87.0;
const TRACK_W: f32 = 239.0;

impl App {
    pub(crate) fn draw_control_center_shortcut(&self, c: &Card, x: f32, y: f32) -> bool {
        let Some(button) = c.edge_control(x - 11.0, y - 10.0, 22.0, 20.0) else { return false; };
        let response = button.hit(x - 11.0, y - 10.0, 22.0, 20.0, "control-center-shortcut")
            .on_hover_text(crate::tr!("控制中心", "Control Center"))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let (hover, _) = button.hover_t(&response);
        let ink = if self.control_center_open { theme::CYAN } else { paint::mix(theme::GRAY, theme::WHITE, hover) };
        button.fill(x - 10.0, y - 9.0, 20.0, 18.0, 5.0,
            Color32::from_white_alpha((hover * 24.0) as u8));
        for (dy, knob) in [(-3.0, -2.0), (3.0, 3.0)] {
            button.seg((x - 6.0, y + dy), (x + 6.0, y + dy), 1.2, ink);
            button.circle(x + knob, y + dy, 2.1, ink);
        }
        response.clicked()
    }

    pub(crate) fn draw_control_center(&mut self, c: &Card, env: &Env, cmds: &mut Vec<Cmd>) {
        c.text(38.0, 25.0, crate::tr!("控制中心", "Control Center"), 18.0, W::Bold, theme::WHITE, H::Left);
        let back = c.hit(9.0, 6.0, 26.0, 25.0, "control-center-back")
            .on_hover_text(crate::tr!("返回原页面", "Back to previous page"));
        paint::chevron(c, 21.0, 18.0, -1.0, 0.0, 0.0);
        if back.clicked() { self.control_center_open = false; }

        c.text(43.0, 57.0, crate::tr!("系统音量", "System volume"), 12.0, W::Regular, theme::GRAY, H::Left);
        if let Some((volume, muted)) = self.volume_ui.filter(|_| env.volume.is_some()) {
            let volume = volume.min(100);
            let mute = c.hit(42.0, 64.0, 33.0, 30.0, "control-center-mute")
                .on_hover_text(if muted { crate::tr!("取消静音", "Unmute") } else { crate::tr!("静音", "Mute") });
            paint::speaker(c, 58.0, 79.0, muted, if muted { theme::GRAY } else { theme::CYAN });
            if mute.clicked() {
                self.volume_ui = Some((volume, !muted));
                self.volume_quiet_until = self.t + 0.9;
                cmds.push(Cmd::ToggleMute);
            }
            let track = c.hit_drag(TRACK_X, 65.0, TRACK_W, 28.0, "control-center-volume");
            let requested = if track.clicked() || track.dragged() {
                track.interact_pointer_pos().map(|p| (((c.to_local(p).x - TRACK_X) / TRACK_W) * 100.0).clamp(0.0, 100.0).round() as u32)
            } else if track.hovered() && c.live {
                let delta = c.ui.ctx().input(|i| i.raw_scroll_delta.y);
                (delta.abs() > 0.5).then(|| (volume as f32 + delta / 120.0 * 4.0).clamp(0.0, 100.0).round() as u32)
            } else { None };
            if let Some(value) = requested.filter(|&value| value != volume || muted) {
                self.volume_ui = Some((value, false));
                self.volume_quiet_until = self.t + 0.9;
                cmds.push(Cmd::SetVolume(value));
            }
            let (volume, muted) = self.volume_ui.unwrap();
            c.fill(TRACK_X, 76.0, TRACK_W, 6.0, 3.0, Color32::from_white_alpha(35));
            if !muted && volume > 0 {
                c.fill(TRACK_X, 76.0, TRACK_W * volume as f32 / 100.0, 6.0, 3.0, theme::CYAN);
            }
            c.text(376.0, 84.0, &format!("{volume}%"), 13.0, W::Bold, theme::WHITE, H::Right);
        } else {
            c.text(43.0, 83.0, crate::tr!("未检测到可用音频设备", "No audio output device detected"), 12.0, W::Regular, theme::GRAY, H::Left);
        }

        for (x, kind, title, shortcut, id) in [
            (43.0, Kind::Screenshot, crate::tr!("截图", "Screenshot"), "Win + Shift + S", "control-center-screenshot"),
            (214.0, Kind::Recording, crate::tr!("录屏", "Screen recording"), "Win + Shift + R", "control-center-recording"),
        ] {
            let response = c.hit(x, 105.0, 162.0, 53.0, id)
                .on_hover_text(crate::tr!("打开 Windows 自带工具", "Open the built-in Windows tool"))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let (hover, press) = c.hover_t(&response);
            c.fill(x, 105.0, 162.0, 53.0, 11.0, Color32::from_white_alpha((18.0 + hover * 18.0 - press * 7.0) as u8));
            c.text(x + 14.0, 127.0, title, 14.0, W::Bold, theme::WHITE, H::Left);
            c.text(x + 14.0, 146.0, shortcut, 10.5, W::Regular, theme::GRAY, H::Left);
            if response.clicked() && c.live { cmds.push(Cmd::SystemCapture(kind)); }
        }
        #[cfg(all(windows, feature="sdk-material"))]
        let forced = self.material_capture_forced;
        #[cfg(not(all(windows, feature="sdk-material")))]
        let forced = false;
        let privacy = c.hit(43.0, 169.0, 333.0, 25.0, "control-center-exclude-capture")
            .on_hover_text(if forced { crate::tr!("当前材质需要隐藏岛仔，停用后恢复原设置", "The current material requires capture exclusion. Your preference returns when it is disabled.") } else { "" });
        c.text(43.0, 186.0, crate::tr!("截图和录屏中隐藏岛仔", "Hide Daozai in captures"), 11.0, W::Regular, theme::GRAY, H::Left);
        let on = forced || self.capture_exclusion_request.unwrap_or(self.settings.exclude_from_capture);
        c.fill(348.0, 174.0, 28.0, 15.0, 7.5, if on { theme::CYAN } else { Color32::from_gray(65) });
        c.circle(if on { 368.5 } else { 355.5 }, 181.5, 5.0, theme::WHITE);
        if privacy.clicked() && !forced {
            self.capture_exclusion_request = Some(!on);
            self.capture_exclusion_error = None;
        }
        c.text(PW / 2.0, 210.0,
            crate::tr!("录屏需 Windows 11 和新版截图工具", "Recording requires Windows 11 and an updated Snipping Tool"),
            10.0, W::Regular, theme::GRAY, H::Center);
    }
}
