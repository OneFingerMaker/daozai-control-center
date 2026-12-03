//! 工作台与控制中心共用一个可排序页面，系统工具各自保留原有入口。
use crate::system_controls::{self as sys, Action, View};
use crate::{
    app::{App, Cmd, Env},
    paint::{self, Card, H},
    system_capture::Kind,
    theme::{self, W},
};
use eframe::egui::{self, Color32};

pub(crate) const HEIGHT: f32 = 350.0;
const TRACK_X: f32 = 87.0;
const TRACK_W: f32 = 239.0;
pub(crate) const WORKBENCH_VOLUME_OFFSET: f32 = 172.0;

pub(crate) fn owns_scroll(view: View, p: egui::Pos2) -> bool {
    let volume_track = |offset_y| {
        egui::Rect::from_min_size(
            egui::pos2(TRACK_X, 65.0 + offset_y),
            egui::vec2(TRACK_W, 28.0),
        )
        .contains(p)
    };
    match view {
        View::Home => {
            volume_track(0.0)
                || egui::Rect::from_min_max(egui::pos2(43.0, 170.0), egui::pos2(376.0, 231.0))
                    .contains(p)
        }
        View::Workbench => volume_track(WORKBENCH_VOLUME_OFFSET),
        _ => true,
    }
}
pub(crate) fn button(
    c: &Card,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    id: impl std::hash::Hash,
    enabled: bool,
) -> bool {
    let r = c
        .hit(x, y, w, 25.0, id)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let hover = if enabled && r.hovered() { 15 } else { 0 };
    c.fill(x, y, w, 25.0, 7.0, Color32::from_white_alpha(18 + hover));
    c.text(
        x + w / 2.0,
        y + 17.0,
        label,
        11.0,
        W::Semibold,
        if enabled { theme::WHITE } else { theme::DIM },
        H::Center,
    );
    enabled && c.live && r.clicked()
}
fn line(c: &Card, y: f32, message: &str, color: Color32) {
    c.text(
        43.0,
        y,
        &c.fit(message, 10.5, W::Regular, 333.0),
        10.5,
        W::Regular,
        color,
        H::Left,
    );
    c.hit(43.0, y - 12.0, 333.0, 16.0, ("control-note", y.to_bits()))
        .on_hover_text(message);
}
fn status(c: &Card, state: &sys::State, lane: usize) {
    if state.busy[lane] {
        line(c, 324.0, crate::tr!("正在处理…", "Working…"), theme::CYAN);
    } else if let Some(error) = &state.errors[lane] {
        line(c, 324.0, error, theme::RED);
    }
}

fn capture_input(
    c: &Card,
    value: &mut String,
    y: f32,
    width: f32,
    id: &str,
    hint: &str,
) -> egui::Response {
    let rect = c.rect(43.0, y, width, 27.0);
    let mut ui = egui::Ui::new(
        c.ui.ctx().clone(),
        egui::Id::new((id, c.live)),
        egui::UiBuilder::new()
            .layer_id(c.painter.layer_id())
            .max_rect(rect)
            .style(c.ui.style().clone()),
    );
    ui.set_clip_rect(c.painter.clip_rect());
    ui.set_opacity(c.painter.opacity());
    if !c.live {
        ui.disable();
    }
    ui.put(
        rect,
        egui::TextEdit::singleline(value)
            .id(egui::Id::new(id))
            .font(c.font(11.0, W::Regular))
            .hint_text(hint),
    )
}

impl App {
    fn control_frame_rate(&mut self, c: &Card) {
        line(
            c,
            57.0,
            crate::tr!(
                "动画与实时数据的目标帧率",
                "Target frame rate for animations and live data"
            ),
            theme::GRAY,
        );
        for (i, rate) in crate::model::FrameRate::ALL.into_iter().enumerate() {
            if button(
                c,
                43.0 + i as f32 * 113.0,
                80.0,
                107.0,
                &format!(
                    "{}{} {}",
                    if self.settings.frame_rate == rate {
                        "• "
                    } else {
                        ""
                    },
                    rate.fps(),
                    crate::tr!("帧", "FPS")
                ),
                ("control-frame-rate", rate.fps()),
                true,
            ) {
                self.settings.frame_rate = rate;
                self.settings.save();
                self.say(format!(
                    "{} {} {}",
                    crate::tr!("已保存", "Saved"),
                    rate.fps(),
                    crate::tr!("帧", "FPS")
                ));
            }
        }
        line(
            c,
            145.0,
            crate::tr!(
                "选择后立即生效并自动保存",
                "Applied immediately and saved automatically"
            ),
            theme::CYAN,
        );
        line(
            c,
            177.0,
            crate::tr!(
                "兼容渲染最高尝试 60 帧；120 帧按 60 帧运行",
                "Compatibility rendering targets up to 60 FPS; 120 uses 60"
            ),
            theme::GRAY,
        );
        line(
            c,
            207.0,
            crate::tr!(
                "空闲、隐藏和数据过期时自动降低刷新",
                "Idle, hidden and stale views reduce their refresh rate"
            ),
            theme::GRAY,
        );
        line(
            c,
            237.0,
            crate::tr!(
                "采样仍为每秒一次，实际帧率取决于硬件",
                "Sampling stays once a second; actual FPS depends on hardware"
            ),
            theme::GRAY,
        );
    }

    fn control_capture_tools(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        use crate::system_capture::Mode;
        self.controls.editing = false;
        for (i, kind) in [Kind::Screenshot, Kind::Recording].into_iter().enumerate() {
            if button(
                c,
                43.0 + i as f32 * 171.0,
                40.0,
                162.0,
                &format!(
                    "{}{}",
                    if self.controls.capture_kind == kind {
                        "• "
                    } else {
                        ""
                    },
                    kind.label()
                ),
                ("capture-kind", i),
                true,
            ) {
                self.controls.capture_kind = kind;
                self.controls.capture_message = None;
            }
        }
        let kind = self.controls.capture_kind;
        for (i, mode, label) in [
            (0, Mode::System, crate::tr!("系统自带", "Windows")),
            (1, Mode::Program, crate::tr!("第三方程序", "Program")),
            (2, Mode::Shortcut, crate::tr!("自定义快捷键", "Shortcut")),
        ] {
            if button(
                c,
                43.0 + i as f32 * 113.0,
                76.0,
                107.0,
                &format!(
                    "{}{}",
                    if self.controls.capture_drafts[kind.index()].mode == mode {
                        "• "
                    } else {
                        ""
                    },
                    label
                ),
                ("capture-mode", i),
                true,
            ) {
                self.controls.capture_drafts[kind.index()].mode = mode;
                self.controls.capture_message = None;
            }
        }
        let tool = &mut self.controls.capture_drafts[kind.index()];
        let mut inputs = vec![];
        match tool.mode {
            Mode::System => {
                line(
                    c,
                    140.0,
                    &format!("Windows · {}", kind.shortcut()),
                    theme::CYAN,
                );
                line(
                    c,
                    167.0,
                    crate::tr!(
                        "使用 Windows 自带截图工具",
                        "Use the built-in Windows Snipping Tool"
                    ),
                    theme::GRAY,
                );
                if kind == Kind::Recording {
                    line(
                        c,
                        189.0,
                        crate::tr!(
                            "区域录屏需要 Windows 11 和新版截图工具",
                            "Recording needs Windows 11 and updated Snipping Tool"
                        ),
                        theme::GRAY,
                    );
                }
            }
            Mode::Program => {
                line(
                    c,
                    125.0,
                    crate::tr!("程序完整路径", "Program path"),
                    theme::GRAY,
                );
                inputs.push(capture_input(
                    c,
                    &mut tool.program,
                    134.0,
                    245.0,
                    "capture-program",
                    "C:\\…\\Tool.exe",
                ));
                if button(
                    c,
                    296.0,
                    134.0,
                    80.0,
                    crate::tr!("选择…", "Browse…"),
                    "capture-browse",
                    true,
                ) {
                    cmds.push(Cmd::ChooseCaptureTool(kind));
                }
                line(
                    c,
                    184.0,
                    crate::tr!("启动参数（可留空）", "Arguments (optional)"),
                    theme::GRAY,
                );
                inputs.push(capture_input(
                    c,
                    &mut tool.arguments,
                    193.0,
                    333.0,
                    "capture-arguments",
                    crate::tr!("按工具说明填写参数", "Use arguments documented by the tool"),
                ));
                line(
                    c,
                    246.0,
                    crate::tr!(
                        "留空仅启动程序；自动截图/录屏由工具决定",
                        "Empty arguments just open the app; capture depends on the tool"
                    ),
                    theme::GRAY,
                );
            }
            Mode::Shortcut => {
                line(
                    c,
                    125.0,
                    crate::tr!("第三方工具的全局快捷键", "The tool's global shortcut"),
                    theme::GRAY,
                );
                inputs.push(capture_input(
                    c,
                    &mut tool.shortcut,
                    134.0,
                    333.0,
                    "capture-shortcut",
                    "F1 / Ctrl+Alt+A / PrintScreen",
                ));
                line(
                    c,
                    189.0,
                    crate::tr!(
                        "工具需先运行，并设置为相同的快捷键",
                        "Start the tool first and configure the same global shortcut"
                    ),
                    theme::GRAY,
                );
                line(
                    c,
                    213.0,
                    crate::tr!(
                        "发送快捷键不代表已经开始录制",
                        "Sending a shortcut does not confirm recording started"
                    ),
                    theme::GRAY,
                );
            }
        }
        self.controls.editing = inputs.iter().any(|r| r.has_focus());
        if inputs.iter().any(|r| r.gained_focus()) {
            cmds.push(Cmd::Focus);
        }
        if inputs.iter().any(|r| r.changed()) {
            self.controls.capture_message = None;
        }
        if button(
            c,
            43.0,
            265.0,
            333.0,
            &format!("{}{}", crate::tr!("保存", "Save "), kind.label()),
            "capture-save",
            true,
        ) {
            let result = tool.validate();
            if result.is_ok() {
                if kind == Kind::Screenshot {
                    self.settings.screenshot_tool = tool.clone();
                } else {
                    self.settings.recording_tool = tool.clone();
                }
                self.settings.save();
            }
            self.controls.capture_message = Some(result);
        }
        if let Some(result) = &self.controls.capture_message {
            match result {
                Ok(()) => line(
                    c,
                    314.0,
                    crate::tr!(
                        "已保存，下次点击时使用此设置",
                        "Saved; used on your next capture"
                    ),
                    theme::CYAN,
                ),
                Err(error) => line(c, 314.0, error, theme::RED),
            }
        }
    }

    pub(crate) fn draw_control_center_shortcut(&self, c: &Card, x: f32, y: f32) -> bool {
        let Some(button) = c.edge_control(x - 11.0, y - 10.0, 22.0, 20.0) else {
            return false;
        };
        let response = button
            .hit(x - 11.0, y - 10.0, 22.0, 20.0, "control-center-shortcut")
            .on_hover_text(crate::tr!("工作台", "Workbench"))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let (hover, _) = button.hover_t(&response);
        let ink = if self.control_center_open {
            theme::CYAN
        } else {
            paint::mix(theme::GRAY, theme::WHITE, hover)
        };
        button.fill(
            x - 10.0,
            y - 9.0,
            20.0,
            18.0,
            5.0,
            Color32::from_white_alpha((hover * 24.0) as u8),
        );
        for (dy, knob) in [(-3.0, -2.0), (3.0, 3.0)] {
            button.seg((x - 6.0, y + dy), (x + 6.0, y + dy), 1.2, ink);
            button.circle(x + knob, y + dy, 2.1, ink);
        }
        response.clicked()
    }

    pub(crate) fn draw_control_volume(
        &mut self,
        c: &Card,
        env: &Env,
        cmds: &mut Vec<Cmd>,
        offset_y: f32,
    ) {
        c.text(
            43.0,
            57.0 + offset_y,
            crate::tr!("系统音量", "System volume"),
            12.0,
            W::Regular,
            theme::GRAY,
            H::Left,
        );
        if let Some((volume, muted)) = self.volume_ui.filter(|_| env.volume.is_some()) {
            let volume = volume.min(100);
            let mute = c
                .hit(42.0, 64.0 + offset_y, 33.0, 30.0, "control-center-mute")
                .on_hover_text(if muted {
                    crate::tr!("取消静音", "Unmute")
                } else {
                    crate::tr!("静音", "Mute")
                });
            paint::speaker(
                c,
                58.0,
                79.0 + offset_y,
                muted,
                if muted { theme::GRAY } else { theme::CYAN },
            );
            if c.live && mute.clicked() {
                self.volume_ui = Some((volume, !muted));
                self.volume_quiet_until = self.t + 0.9;
                cmds.push(Cmd::ToggleMute);
            }
            let track = c.hit_drag(
                TRACK_X,
                65.0 + offset_y,
                TRACK_W,
                28.0,
                "control-center-volume",
            );
            let requested = if c.live && (track.clicked() || track.dragged()) {
                track.interact_pointer_pos().map(|p| {
                    (((c.to_local(p).x - TRACK_X) / TRACK_W) * 100.0)
                        .clamp(0.0, 100.0)
                        .round() as u32
                })
            } else if track.hovered() && c.live {
                let delta = c.ui.ctx().input(|i| i.raw_scroll_delta.y);
                (delta.abs() > 0.5).then(|| {
                    (volume as f32 + delta / 120.0 * 4.0)
                        .clamp(0.0, 100.0)
                        .round() as u32
                })
            } else {
                None
            };
            if let Some(value) = requested.filter(|&value| value != volume || muted) {
                self.volume_ui = Some((value, false));
                self.volume_quiet_until = self.t + 0.9;
                cmds.push(Cmd::SetVolume(value));
            }
            let (volume, muted) = self.volume_ui.unwrap();
            c.fill(
                TRACK_X,
                76.0 + offset_y,
                TRACK_W,
                6.0,
                3.0,
                Color32::from_white_alpha(35),
            );
            if !muted && volume > 0 {
                c.fill(
                    TRACK_X,
                    76.0 + offset_y,
                    TRACK_W * volume as f32 / 100.0,
                    6.0,
                    3.0,
                    theme::CYAN,
                );
            }
            c.text(
                376.0,
                84.0 + offset_y,
                &format!("{volume}%"),
                13.0,
                W::Bold,
                theme::WHITE,
                H::Right,
            );
        } else {
            c.text(
                43.0,
                83.0 + offset_y,
                crate::tr!("未检测到可用音频设备", "No audio output device detected"),
                12.0,
                W::Regular,
                theme::GRAY,
                H::Left,
            );
        }
    }

    pub(crate) fn draw_control_center(&mut self, c: &Card, env: &Env, cmds: &mut Vec<Cmd>) {
        let view = self.controls.view;
        let title = match view {
            View::Workbench => crate::tr!("工作台", "Workbench"),
            View::Extras => crate::tr!("更多功能", "More tools"),
            View::Interaction => crate::tr!("灵动交互", "Interaction"),
            View::Market => crate::tr!("自选行情", "Market watch"),
            View::Notifications => crate::tr!("通知中心", "Alerts"),
            View::Home => crate::tr!("系统控制", "System controls"),
            View::Displays => crate::tr!("屏幕亮度", "Display brightness"),
            View::Wifi => "Wi-Fi",
            View::Memory => crate::tr!("内存优化", "Memory"),
            View::SystemMemory => crate::tr!("系统级清理", "System trim"),
            View::CaptureTools => crate::tr!("截图与录屏", "Capture tools"),
            View::FrameRate => crate::tr!("帧率设置", "Frame rate"),
            View::Metrics => crate::tr!("性能曲线", "Performance charts"),
            View::Images => crate::tr!("图片与任务", "Images & tasks"),
        };
        c.text(38.0, 25.0, title, 18.0, W::Bold, theme::WHITE, H::Left);
        if matches!(view, View::Workbench | View::Home) {
            if let Some(header) = c.edge_control(380.0, 4.0, 28.0, 28.0) {
                let settings = header
                    .hit(380.0, 4.0, 28.0, 28.0, "page-settings")
                    .on_hover_text(crate::tr!("工作台设置", "Workbench settings"));
                paint::gear(&header.scaled(394.0, 18.0, 0.8), 394.0, 18.0, theme::GRAY);
                if header.live && settings.clicked() {
                    self.settings_tab = crate::extras::SETTINGS_TAB_CONTROL_CENTER;
                    self.open_settings();
                }
            }
        }
        let back = c
            .hit(9.0, 6.0, 26.0, 25.0, "control-center-back")
            .on_hover_text(
                if view == View::Notifications && self.notification_center.selected.is_some() {
                    crate::tr!("返回列表", "Back to list")
                } else if view == View::Images && self.image_tools.return_view == View::Home {
                    crate::tr!("返回系统控制", "Back to system controls")
                } else if view == View::Extras && self.workbench_return
                    || view == View::Images
                    || view == View::Home && self.workbench_return
                {
                    crate::tr!("返回工作台", "Back to Workbench")
                } else if matches!(view, View::Market | View::Interaction | View::Notifications) {
                    crate::tr!("返回更多功能", "Back to more tools")
                } else if view == View::Home || view == View::Workbench {
                    crate::tr!("返回原页面", "Back to previous page")
                } else if view == View::SystemMemory {
                    crate::tr!("返回内存优化", "Back to memory optimization")
                } else {
                    crate::tr!("返回系统控制", "Back to system controls")
                },
            );
        paint::chevron(c, 21.0, 18.0, -1.0, 0.0, 0.0);
        if c.live && back.clicked() {
            if view == View::Notifications && self.notification_center.selected.take().is_some() {
                return;
            }
            if view == View::Workbench || (view == View::Home && !self.workbench_return) {
                self.leave_control_center();
                return;
            }
            self.controls.show(if view == View::Images {
                self.image_tools.return_view
            } else if matches!(view, View::Market | View::Interaction | View::Notifications) {
                View::Extras
            } else if self.workbench_return && matches!(view, View::Home | View::Extras) {
                View::Workbench
            } else if view == View::SystemMemory {
                View::Memory
            } else {
                View::Home
            });
            return;
        }
        if matches!(view, View::Home | View::Workbench)
            && button(
                c,
                if view == View::Home { 245.0 } else { 315.0 },
                6.0,
                61.0,
                crate::tr!("更多功能", "More tools"),
                "island-extras-entry",
                true,
            )
        {
            self.controls.show(View::Extras);
            return;
        }
        if view != View::Home {
            match view {
                View::Workbench => self.draw_workbench(c, env, cmds),
                View::Extras => self.draw_island_extras(c),
                View::Interaction => self.draw_island_interaction(c),
                View::Market => self.draw_market_watch(c, cmds),
                View::Notifications => self.draw_notification_center(c, cmds),
                View::Displays => self.control_displays(c, cmds),
                View::Wifi => self.control_wifi(c, cmds),
                View::Memory => self.control_memory(c, cmds),
                View::SystemMemory => self.control_system_memory(c, cmds),
                View::CaptureTools => self.control_capture_tools(c, cmds),
                View::FrameRate => self.control_frame_rate(c),
                View::Metrics => self.control_metrics(c),
                View::Images => self.draw_image_tools(c, cmds),
                _ => {}
            }
            return;
        }

        if button(
            c,
            315.0,
            6.0,
            61.0,
            crate::tr!("工具设置", "Tools"),
            "control-capture-settings",
            true,
        ) {
            self.controls.show(View::CaptureTools);
            self.controls.capture_drafts = [
                self.settings.screenshot_tool.clone(),
                self.settings.recording_tool.clone(),
            ];
            self.controls.capture_message = None;
            return;
        }
        self.draw_control_volume(c, env, cmds, 0.0);

        for (x, kind, title, id) in [
            (
                43.0,
                Kind::Screenshot,
                crate::tr!("截图", "Screenshot"),
                "control-center-screenshot",
            ),
            (
                214.0,
                Kind::Recording,
                crate::tr!("录屏", "Screen recording"),
                "control-center-recording",
            ),
        ] {
            let tool = if kind == Kind::Screenshot {
                &self.settings.screenshot_tool
            } else {
                &self.settings.recording_tool
            };
            let shortcut = tool.summary(kind);
            let response = c
                .hit(x, 105.0, 162.0, 53.0, id)
                .on_hover_text(crate::tr!(
                    "使用已保存的工具设置；右上角可选择系统工具、第三方程序或快捷键",
                    "Use the saved tool; choose Windows, a program or a shortcut in Tools"
                ))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let (hover, press) = c.hover_t(&response);
            c.fill(
                x,
                105.0,
                162.0,
                53.0,
                11.0,
                Color32::from_white_alpha((18.0 + hover * 18.0 - press * 7.0) as u8),
            );
            c.text(x + 14.0, 127.0, title, 14.0, W::Bold, theme::WHITE, H::Left);
            c.text(
                x + 14.0,
                146.0,
                &c.fit(&shortcut, 10.5, W::Regular, 134.0),
                10.5,
                W::Regular,
                theme::GRAY,
                H::Left,
            );
            if response.clicked() && c.live {
                cmds.push(Cmd::SystemCapture(kind));
            }
        }
        if button(
            c,
            43.0,
            169.0,
            233.0,
            crate::tr!("屏幕亮度 · 选择显示器", "Brightness · choose a display"),
            "control-center-displays",
            true,
        ) {
            self.controls.show(View::Displays);
        }
        if button(
            c,
            284.0,
            169.0,
            92.0,
            crate::tr!("图片任务", "Images"),
            "control-image-tools",
            true,
        ) {
            self.show_image_tools();
        }
        self.control_brightness(c, 197.0, cmds);
        for (x, view, title, id) in [
            (43.0, View::Wifi, "Wi-Fi", "control-center-wifi"),
            (
                214.0,
                View::Memory,
                crate::tr!("内存优化", "Memory optimization"),
                "control-center-memory",
            ),
        ] {
            if button(c, x, 239.0, 162.0, title, id, true) {
                self.controls.show(view);
            }
        }
        if button(
            c,
            43.0,
            270.0,
            245.0,
            crate::tr!(
                "性能曲线 · 自选显示",
                "Performance charts · choose what to show"
            ),
            "control-center-metrics",
            true,
        ) {
            self.controls.show(View::Metrics);
        }
        if button(
            c,
            296.0,
            270.0,
            80.0,
            &format!(
                "{} {}",
                crate::tr!("帧率", "FPS"),
                self.settings.frame_rate.fps()
            ),
            "control-center-frame-rate",
            true,
        ) {
            self.controls.show(View::FrameRate);
        }
        #[cfg(all(windows, feature = "sdk-material"))]
        let forced = self.material_capture_forced;
        #[cfg(not(all(windows, feature = "sdk-material")))]
        let forced = false;
        let privacy = c.hit(43.0, 300.0, 333.0, 25.0, "control-center-exclude-capture")
            .on_hover_text(if forced { crate::tr!("当前材质需要隐藏岛仔，停用后恢复原设置", "The current material requires capture exclusion. Your preference returns when it is disabled.") } else { "" });
        c.text(
            43.0,
            317.0,
            crate::tr!("截图和录屏中隐藏岛仔", "Hide Daozai in captures"),
            11.0,
            W::Regular,
            theme::GRAY,
            H::Left,
        );
        let on = forced
            || self
                .capture_exclusion_request
                .unwrap_or(self.settings.exclude_from_capture);
        c.fill(
            348.0,
            305.0,
            28.0,
            15.0,
            7.5,
            if on {
                theme::CYAN
            } else {
                Color32::from_gray(65)
            },
        );
        c.circle(if on { 368.5 } else { 355.5 }, 312.5, 5.0, theme::WHITE);
        if privacy.clicked() && !forced {
            self.capture_exclusion_request = Some(!on);
            self.capture_exclusion_error = None;
        }
    }

    fn control_brightness(&mut self, c: &Card, y: f32, cmds: &mut Vec<Cmd>) {
        let s = &mut self.controls;
        let Some(display) = s.displays.get(s.display) else {
            let message = if s.busy[0] {
                crate::tr!("正在读取屏幕亮度…", "Reading display brightness…")
            } else {
                s.errors[0].as_deref().unwrap_or(crate::tr!(
                    "未检测到可调节的屏幕",
                    "No adjustable display detected"
                ))
            };
            line(c, y + 16.0, message, theme::GRAY);
            return;
        };
        let Some(level) = display.level else {
            line(c, y + 16.0, &display.note, theme::GRAY);
            return;
        };
        let mut value = s.draft.unwrap_or(level);
        let track = c.hit_drag(43.0, y, 263.0, 25.0, "control-center-brightness");
        if !s.busy[0] && c.live {
            if track.clicked() || track.dragged() {
                if let Some(p) = track.interact_pointer_pos() {
                    value = ((c.to_local(p).x - 43.0) / 263.0 * 100.0)
                        .clamp(0.0, 100.0)
                        .round() as u32;
                    s.draft = Some(value);
                }
            }
            if track.drag_stopped() || track.clicked() {
                if let Some(level) = s.draft.take().filter(|v| *v != level) {
                    cmds.push(Cmd::Control(Action::Brightness {
                        id: display.id.clone(),
                        level,
                    }));
                }
            }
        }
        c.fill(
            43.0,
            y + 10.0,
            263.0,
            6.0,
            3.0,
            Color32::from_white_alpha(35),
        );
        c.fill(
            43.0,
            y + 10.0,
            263.0 * value as f32 / 100.0,
            6.0,
            3.0,
            if s.busy[0] { theme::GRAY } else { theme::CYAN },
        );
        c.text(
            376.0,
            y + 17.0,
            &format!("{value}%"),
            13.0,
            W::Bold,
            theme::WHITE,
            H::Right,
        );
        if let Some(error) = &s.errors[0] {
            track.on_hover_text(error);
        } else {
            track.on_hover_text(&display.name);
        }
    }

    fn control_displays(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        if button(
            c,
            296.0,
            39.0,
            80.0,
            crate::tr!("刷新", "Refresh"),
            "control-displays-refresh",
            !self.controls.busy[0],
        ) {
            cmds.push(Cmd::Control(Action::Displays));
        }
        let max = self.controls.displays.len().saturating_sub(4);
        self.control_pages(c, 185.0, max);
        for (i, d) in self
            .controls
            .displays
            .iter()
            .enumerate()
            .skip(self.controls.first)
            .take(4)
        {
            let y = 70.0 + (i - self.controls.first) as f32 * 27.0;
            let name = format!(
                "{} {}",
                if i == self.controls.display {
                    "●"
                } else {
                    "○"
                },
                d.name
            );
            if button(
                c,
                43.0,
                y,
                333.0,
                &c.fit(&name, 11.0, W::Semibold, 310.0),
                ("control-display", i),
                !self.controls.busy[0],
            ) {
                self.controls.display = i;
                self.controls.draft = None;
            }
        }
        self.control_brightness(c, 219.0, cmds);
        line(
            c,
            270.0,
            crate::tr!(
                "外接屏需支持并开启 DDC/CI",
                "External displays require DDC/CI enabled"
            ),
            theme::GRAY,
        );
        line(
            c,
            289.0,
            crate::tr!(
                "拖动后松开应用；刷新可同步系统更改",
                "Release to apply; refresh to sync system changes"
            ),
            theme::GRAY,
        );
        status(c, &self.controls, 0);
    }

    fn control_pages(&mut self, c: &Card, y: f32, max: usize) {
        self.controls.first = self.controls.first.min(max);
        if button(
            c,
            262.0,
            y,
            52.0,
            "‹",
            "control-list-prev",
            self.controls.first > 0,
        ) {
            self.controls.first = self.controls.first.saturating_sub(4);
        }
        if button(
            c,
            324.0,
            y,
            52.0,
            "›",
            "control-list-next",
            self.controls.first < max,
        ) {
            self.controls.first = (self.controls.first + 4).min(max);
        }
    }

    fn control_wifi(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        let busy = self.controls.busy[1];
        let count = self.controls.wifi.adapters.len();
        if count > 1
            && button(
                c,
                43.0,
                40.0,
                333.0,
                &c.fit(
                    &format!(
                        "{}  ›",
                        self.controls.wifi.adapters[self.controls.adapter].name
                    ),
                    11.0,
                    W::Semibold,
                    300.0,
                ),
                "control-wifi-adapter",
                !busy,
            )
        {
            self.controls.adapter = (self.controls.adapter + 1) % count;
            self.controls.first = 0;
            self.controls.clear_input();
        } else if count <= 1 {
            line(
                c,
                58.0,
                self.controls
                    .wifi
                    .adapters
                    .first()
                    .map(|a| a.name.as_str())
                    .unwrap_or(crate::tr!(
                        "未检测到无线网卡",
                        "No wireless adapter detected"
                    )),
                theme::GRAY,
            );
        }
        let adapter = self
            .controls
            .wifi
            .adapters
            .get(self.controls.adapter)
            .cloned();
        if let Some(a) = &adapter {
            if button(
                c,
                43.0,
                73.0,
                72.0,
                if a.enabled { "Wi-Fi ON" } else { "Wi-Fi OFF" },
                "control-wifi-radio",
                !busy && (!a.hardware_off || a.enabled),
            ) {
                cmds.push(Cmd::Control(Action::WifiRadio {
                    adapter: a.id.clone(),
                    enabled: !a.enabled,
                }));
            }
            if button(
                c,
                123.0,
                73.0,
                67.0,
                crate::tr!("扫描", "Scan"),
                "control-wifi-scan",
                !busy && a.enabled,
            ) {
                cmds.push(Cmd::Control(Action::WifiScan(a.id.clone())));
            }
        }
        if button(
            c,
            198.0,
            73.0,
            67.0,
            crate::tr!("刷新", "Refresh"),
            "control-wifi-refresh",
            !busy,
        ) {
            cmds.push(Cmd::Control(Action::WifiRead));
        }
        if button(
            c,
            273.0,
            73.0,
            103.0,
            crate::tr!("系统设置", "Windows"),
            "control-wifi-settings",
            true,
        ) {
            cmds.push(Cmd::Open("ms-settings:network-wifi".into()));
        }
        let networks: Vec<_> = self
            .controls
            .wifi
            .networks
            .iter()
            .filter(|n| adapter.as_ref().is_some_and(|a| a.id == n.adapter))
            .cloned()
            .collect();
        self.control_pages(c, 240.0, networks.len().saturating_sub(4));
        for (i, n) in networks
            .iter()
            .enumerate()
            .skip(self.controls.first)
            .take(4)
        {
            let y = 105.0 + (i - self.controls.first) as f32 * 32.0;
            let text = format!(
                "{}{}",
                if n.connected {
                    "● "
                } else if !n.profile.is_empty() {
                    "• "
                } else {
                    ""
                },
                n.name
            );
            let r = c
                .hit(43.0, y, 333.0, 29.0, ("control-wifi-network", i))
                .on_hover_text(&n.name);
            let chosen = self.controls.network.as_ref().is_some_and(|v| {
                v.adapter == n.adapter && v.ssid == n.ssid && v.security == n.security
            });
            c.fill(
                43.0,
                y,
                333.0,
                29.0,
                7.0,
                Color32::from_white_alpha(if chosen { 38 } else { 14 }),
            );
            c.text(
                53.0,
                y + 19.0,
                &c.fit(&text, 11.5, W::Semibold, 235.0),
                11.5,
                W::Semibold,
                theme::WHITE,
                H::Left,
            );
            c.text(
                366.0,
                y + 19.0,
                &format!(
                    "{}% {}",
                    n.signal,
                    if n.security == sys::Security::Open {
                        "○"
                    } else {
                        "•"
                    }
                ),
                10.0,
                W::Regular,
                theme::GRAY,
                H::Right,
            );
            if r.clicked() && !busy {
                self.controls.clear_input();
                self.controls.network = Some(n.clone());
            }
        }
        if networks.is_empty() {
            line(
                c,
                144.0,
                if adapter.as_ref().is_some_and(|a| a.hardware_off) {
                    crate::tr!(
                        "请检查飞行模式或无线硬件开关",
                        "Check airplane mode or the hardware radio switch"
                    )
                } else {
                    crate::tr!(
                        "打开 Wi-Fi 后扫描附近网络",
                        "Turn Wi-Fi on and scan nearby networks"
                    )
                },
                theme::GRAY,
            );
        }
        self.controls.editing = false;
        if let Some(network) = self.controls.network.clone() {
            let current = networks
                .iter()
                .find(|n| n.ssid == network.ssid && n.security == network.security);
            if current.is_some_and(|n| n.connected) {
                if button(
                    c,
                    43.0,
                    271.0,
                    333.0,
                    crate::tr!("断开所选网络", "Disconnect selected network"),
                    "control-wifi-disconnect",
                    !busy,
                ) {
                    cmds.push(Cmd::Control(Action::WifiDisconnect(
                        network.adapter.clone(),
                    )));
                }
            } else if network.profile.is_empty() && network.security == sys::Security::System {
                line(
                    c,
                    288.0,
                    crate::tr!(
                        "此网络请在系统设置中完成认证",
                        "Complete this network's authentication in Windows"
                    ),
                    theme::GRAY,
                );
            } else {
                if network.profile.is_empty() && network.security == sys::Security::Wpa2 {
                    let rect = c.rect(43.0, 272.0, 213.0, 24.0);
                    let mut ui = egui::Ui::new(
                        c.ui.ctx().clone(),
                        egui::Id::new(("control-wifi-form", c.live)),
                        egui::UiBuilder::new()
                            .layer_id(c.painter.layer_id())
                            .max_rect(rect)
                            .style(c.ui.style().clone()),
                    );
                    ui.set_clip_rect(c.painter.clip_rect());
                    ui.set_opacity(c.painter.opacity());
                    if !c.live || busy {
                        ui.disable();
                    }
                    let r = ui.put(
                        rect,
                        egui::TextEdit::singleline(&mut self.controls.password)
                            .password(true)
                            .id(egui::Id::new("control-wifi-password"))
                            .hint_text(crate::tr!("Wi-Fi 密码", "Wi-Fi password"))
                            .font(c.font(11.0, W::Regular)),
                    );
                    self.controls.editing = r.has_focus();
                    if r.gained_focus() {
                        cmds.push(Cmd::Focus);
                    }
                } else {
                    line(
                        c,
                        288.0,
                        if network.profile.is_empty() {
                            crate::tr!("开放网络", "Open network")
                        } else {
                            crate::tr!("使用已保存的凭据", "Use saved credentials")
                        },
                        theme::GRAY,
                    );
                }
                if button(
                    c,
                    265.0,
                    271.0,
                    111.0,
                    crate::tr!("连接", "Connect"),
                    "control-wifi-connect",
                    !busy && current.is_some() && adapter.as_ref().is_some_and(|a| a.enabled),
                ) {
                    let password = std::mem::take(&mut self.controls.password);
                    self.controls.editing = false;
                    cmds.push(Cmd::Control(Action::WifiConnect { network, password }));
                }
            }
        }
        if button(
            c,
            43.0,
            299.0,
            138.0,
            crate::tr!("位置权限设置", "Location permissions"),
            "control-wifi-location",
            true,
        ) {
            cmds.push(Cmd::Open("ms-settings:privacy-location".into()));
        }
        // 把状态放在右侧，避免覆盖系统权限入口。
        if busy {
            c.text(
                376.0,
                317.0,
                crate::tr!("正在处理…", "Working…"),
                10.0,
                W::Regular,
                theme::CYAN,
                H::Right,
            );
        }
        if let Some(error) = self.controls.errors[1].as_deref().or_else(|| {
            (!self.controls.wifi.note.is_empty()).then_some(self.controls.wifi.note.as_str())
        }) {
            c.text(
                376.0,
                316.0,
                &c.fit(error, 10.0, W::Regular, 184.0),
                10.0,
                W::Regular,
                theme::RED,
                H::Right,
            );
            c.hit(188.0, 299.0, 188.0, 25.0, "control-wifi-error")
                .on_hover_text(error);
        }
    }

    fn control_memory(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        let s = &self.controls;
        line(
            c,
            57.0,
            &format!(
                "{} {} / {}",
                crate::tr!("系统可用", "Available"),
                sys::mib(s.memory.available),
                sys::mib(s.memory.total)
            ),
            theme::GRAY,
        );
        for (x, width, processes, label, id) in [
            (
                43.0,
                80.0,
                false,
                crate::tr!("系统优化", "System"),
                "control-memory-system-tab",
            ),
            (
                130.0,
                82.0,
                true,
                crate::tr!("进程整理", "Processes"),
                "control-memory-processes",
            ),
        ] {
            if button(c, x, 65.0, width, label, id, true) {
                self.controls.memory_processes = processes;
            }
            if self.controls.memory_processes == processes {
                c.fill(x + 10.0, 88.0, width - 20.0, 2.0, 1.0, theme::CYAN);
            }
        }
        if button(
            c,
            219.0,
            65.0,
            87.0,
            crate::tr!("高级清理", "Advanced"),
            "control-memory-system",
            !self.controls.busy[2],
        ) {
            self.controls.show(View::SystemMemory);
            return;
        }
        if button(
            c,
            313.0,
            65.0,
            63.0,
            crate::tr!("刷新", "Refresh"),
            "control-memory-refresh",
            !self.controls.busy[2],
        ) {
            cmds.push(Cmd::Control(Action::Memory));
        }
        if self.controls.memory_processes {
            self.control_memory_processes(c, cmds);
        } else {
            self.control_memory_optimization(c, cmds);
        }
    }

    fn control_memory_optimization(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        let s = &mut self.controls;
        for (i, region) in sys::MemoryRegion::ALL.into_iter().enumerate() {
            let selected = match region {
                sys::MemoryRegion::WorkingSets => &mut s.optimize_options.working_sets,
                sys::MemoryRegion::FileCache => &mut s.optimize_options.file_cache,
                sys::MemoryRegion::LowPriorityStandby => {
                    &mut s.optimize_options.low_priority_standby
                }
            };
            let y = 98.0 + i as f32 * 36.0;
            let response = c
                .hit(43.0, y, 333.0, 34.0, ("control-memory-region", i))
                .on_hover_text(region.description());
            c.text(
                43.0,
                y + 16.0,
                if *selected { "☑" } else { "□" },
                12.0,
                W::Regular,
                if *selected { theme::CYAN } else { theme::GRAY },
                H::Left,
            );
            c.text(
                63.0,
                y + 16.0,
                region.title(),
                11.5,
                W::Semibold,
                theme::WHITE,
                H::Left,
            );
            c.text(
                63.0,
                y + 30.0,
                &c.fit(region.description(), 9.5, W::Regular, 313.0),
                9.5,
                W::Regular,
                theme::GRAY,
                H::Left,
            );
            if response.clicked() && c.live && !s.busy[2] {
                *selected = !*selected;
            }
        }
        if button(
            c,
            43.0,
            211.0,
            333.0,
            crate::tr!(
                "一键优化 · 需要管理员授权",
                "Optimize · administrator approval"
            ),
            "control-memory-optimize",
            !s.busy[2] && s.optimize_options.mask() != 0,
        ) {
            cmds.push(Cmd::Control(Action::Optimize(s.optimize_options)));
        }
        if let Some(result) = s
            .optimization
            .as_ref()
            .filter(|_| !s.busy[2] && s.errors[2].is_none())
        {
            let after = result
                .after_available
                .map(sys::mib)
                .unwrap_or_else(|| crate::tr!("未能测量", "Unavailable").into());
            let summary = format!(
                "{} {}/{} · {} {} → {}",
                crate::tr!("完成", "Completed"),
                result.succeeded(),
                result.steps.len(),
                crate::tr!("可用", "Available"),
                sys::mib(result.before_available),
                after
            );
            line(
                c,
                254.0,
                &summary,
                if result.succeeded() == result.steps.len() {
                    theme::CYAN
                } else {
                    theme::RED
                },
            );
            c.hit(43.0, 238.0, 333.0, 20.0, "control-memory-optimize-result")
                .on_hover_text(format!("{summary}\n{}\n{}", crate::tr!(
                    "系统可用内存的前后快照；变化也受其他程序影响，内存可能回升。",
                    "Available-memory snapshots; other programs affect the change and memory can grow again."
                ), result.note));
            for (i, step) in result.steps.iter().enumerate() {
                line(
                    c,
                    274.0 + i as f32 * 17.0,
                    &format!("{} · {}", step.region.title(), step.status.label()),
                    if step.status == sys::OptimizeStatus::Succeeded {
                        theme::GRAY
                    } else {
                        theme::RED
                    },
                );
            }
            if !result.note.is_empty() {
                line(c, 326.0, &result.note, theme::RED);
            }
        } else if !s.busy[2] && s.errors[2].is_none() {
            line(
                c,
                261.0,
                crate::tr!(
                    "点击后申请管理员权限，仅本次优化使用",
                    "Requests administrator approval for this operation"
                ),
                theme::GRAY,
            );
            line(
                c,
                281.0,
                crate::tr!(
                    "应用可能重新占用内存，不会关闭程序",
                    "Apps may use memory again; no programs are closed"
                ),
                theme::GRAY,
            );
        }
        if s.busy[2] || s.errors[2].is_some() {
            status(c, s, 2);
        }
    }

    fn control_memory_processes(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        let s = &self.controls;
        let max = s.memory.processes.len().saturating_sub(5);
        self.control_pages(c, 225.0, max);
        for (i, p) in self
            .controls
            .memory
            .processes
            .iter()
            .enumerate()
            .skip(self.controls.first)
            .take(5)
        {
            let y = 90.0 + (i - self.controls.first) as f32 * 26.0;
            let on = self.controls.selected.contains(&p.target);
            let r = c
                .hit(43.0, y, 333.0, 24.0, ("control-memory-process", i))
                .on_hover_text(format!("{} · PID {}", p.name, p.target.pid));
            c.text(
                43.0,
                y + 17.0,
                if on { "☑" } else { "□" },
                12.0,
                W::Regular,
                if on { theme::CYAN } else { theme::GRAY },
                H::Left,
            );
            c.text(
                63.0,
                y + 17.0,
                &c.fit(&p.name, 11.0, W::Regular, 220.0),
                11.0,
                W::Regular,
                theme::WHITE,
                H::Left,
            );
            c.text(
                376.0,
                y + 17.0,
                &sys::mib(p.working_set),
                10.5,
                W::Regular,
                theme::GRAY,
                H::Right,
            );
            if r.clicked() && !self.controls.busy[2] {
                if on {
                    self.controls.selected.remove(&p.target);
                } else {
                    self.controls.selected.insert(p.target.clone());
                }
            }
        }
        let label = format!(
            "{} ({})",
            crate::tr!("整理所选进程", "Trim selected"),
            self.controls.selected.len()
        );
        if button(
            c,
            43.0,
            256.0,
            195.0,
            &label,
            "control-memory-trim",
            !self.controls.busy[2] && !self.controls.selected.is_empty(),
        ) {
            cmds.push(Cmd::Control(Action::Trim(
                self.controls.selected.iter().cloned().collect(),
            )));
        }
        if button(
            c,
            246.0,
            256.0,
            130.0,
            crate::tr!("整理全部进程", "Trim all"),
            "control-memory-trim-all",
            !self.controls.busy[2] && !self.controls.memory.processes.is_empty(),
        ) {
            cmds.push(Cmd::Control(Action::Trim(
                self.controls
                    .memory
                    .processes
                    .iter()
                    .map(|p| p.target.clone())
                    .collect(),
            )));
        }
        if let Some(r) = self
            .controls
            .trim
            .as_ref()
            .filter(|_| !self.controls.busy[2] && self.controls.errors[2].is_none())
        {
            line(
                c,
                299.0,
                &format!(
                    "{} → {} · 成功 {} / 失败 {} / 未测量 {}",
                    sys::mib(r.before),
                    sys::mib(r.after),
                    r.succeeded,
                    r.failed,
                    r.unmeasured
                ),
                theme::CYAN,
            );
            line(
                c,
                316.0,
                if r.note.is_empty() {
                    crate::tr!(
                        "工作集前后占用；应用可能重新占用内存",
                        "Working set before / after; memory can grow again"
                    )
                } else {
                    &r.note
                },
                theme::GRAY,
            );
        } else {
            line(
                c,
                301.0,
                crate::tr!(
                    "手动整理当前用户的进程，内存可能回升",
                    "Manually trim your processes; memory can grow again"
                ),
                theme::GRAY,
            );
        }
        if self.controls.busy[2] || self.controls.errors[2].is_some() {
            status(c, &self.controls, 2);
        }
    }

    fn control_system_memory(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        use sys::admin_memory::{Outcome, Selection};
        let s = &self.controls;
        line(
            c,
            57.0,
            &format!(
                "{} {} / {}",
                crate::tr!("系统可用", "Available"),
                sys::mib(s.memory.available),
                sys::mib(s.memory.total)
            ),
            theme::GRAY,
        );
        if button(
            c,
            43.0,
            70.0,
            333.0,
            crate::tr!("清理全部待机页", "Purge all standby pages"),
            "control-system-standby",
            !s.busy[2],
        ) {
            cmds.push(Cmd::Control(Action::SystemTrim(Selection::Standby)));
        }
        line(
            c,
            119.0,
            crate::tr!(
                "点击后请求管理员授权，仅执行本次清理",
                "Click to approve a one-time administrator operation"
            ),
            theme::GRAY,
        );
        line(
            c,
            140.0,
            crate::tr!(
                "待机内存已计入可用内存，清理后未必增加",
                "Standby is already available; the value may not rise"
            ),
            theme::GRAY,
        );
        line(
            c,
            161.0,
            crate::tr!(
                "缓存会重新建立，随后打开应用可能稍慢",
                "Caches rebuild; the next app access may be slower"
            ),
            theme::GRAY,
        );
        line(
            c,
            192.0,
            crate::tr!(
                "清理文件缓存或低优先级待机页，请返回「系统优化」",
                "For file cache or low-priority standby, return to System optimization"
            ),
            theme::GRAY,
        );
        if let Some(report) = s
            .system_trim
            .as_ref()
            .filter(|_| !s.busy[2] && s.errors[2].is_none())
        {
            for (y, label, outcome) in [
                (251.0, crate::tr!("系统缓存", "File cache"), report.cache),
                (269.0, crate::tr!("待机内存", "Standby"), report.standby),
            ] {
                if outcome == Outcome::Skipped {
                    continue;
                }
                line(
                    c,
                    y,
                    &format!("{label}：{}", outcome.label()),
                    if outcome == Outcome::Success {
                        theme::CYAN
                    } else {
                        theme::GRAY
                    },
                );
            }
            let amount = |value: Option<u64>| value.map(sys::mib).unwrap_or_else(|| "—".into());
            line(
                c,
                290.0,
                &format!(
                    "{} {} → {}",
                    crate::tr!("请求前 / 完成后可用", "Available before request / after"),
                    amount(report.available_before),
                    amount(report.available_after)
                ),
                theme::GRAY,
            );
        }
        if button(
            c,
            43.0,
            300.0,
            130.0,
            crate::tr!("刷新内存", "Refresh memory"),
            "control-system-refresh",
            !s.busy[2],
        ) {
            cmds.push(Cmd::Control(Action::Memory));
        }
        if s.busy[2] {
            line(
                c,
                248.0,
                crate::tr!(
                    "等待管理员确认或正在清理…",
                    "Waiting for approval or cleaning…"
                ),
                theme::CYAN,
            );
        } else if let Some(error) = &s.errors[2] {
            line(c, 251.0, error, theme::RED);
        }
    }
}
