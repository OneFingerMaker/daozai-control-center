//! 工作台只聚合现有操作；页面身份和各模块的启用状态仍由原导航维护。
use crate::{
    app::{App, Cmd, Env, CALENDAR_PAGE, FOCUS_PAGE, SHELF_PAGE},
    image_tasks::TaskStatus,
    paint::{self, Card, H},
    system_capture::Kind,
    system_controls::View,
    theme::{self, W},
};
use eframe::egui::{self, Color32};

fn surface(c: &Card, bounds: [f32; 4], id: &str, primary: bool) -> egui::Response {
    let [x, y, width, height] = bounds;
    let response = c
        .hit(x, y, width, height, id)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let (hover, press) = c.hover_t(&response);
    let radius = if primary { 12.0 } else { 9.0 };
    let fill = if primary {
        paint::alpha(theme::CYAN, 0.09 + hover * 0.05 - press * 0.025)
    } else {
        Color32::from_white_alpha((17.0 + hover * 15.0 - press * 6.0) as u8)
    };
    c.fill(x, y, width, height, radius, fill);
    if primary {
        c.stroke(
            x,
            y,
            width,
            height,
            radius,
            1.0,
            paint::alpha(theme::CYAN, 0.28 + hover * 0.18),
        );
    }
    response
}

impl App {
    pub(crate) fn draw_workbench(&mut self, c: &Card, env: &Env, cmds: &mut Vec<Cmd>) {
        let image = surface(c, [43.0, 42.0, 333.0, 54.0], "workbench-images", true);
        c.text(
            57.0,
            64.0,
            crate::tr!("图片处理", "Image tools"),
            16.0,
            W::Bold,
            theme::WHITE,
            H::Left,
        );
        c.text(
            57.0,
            84.0,
            &c.fit(
                crate::tr!(
                    "打码、压缩、PNG / JPEG / WebP 转换",
                    "Redact, compress and convert PNG / JPEG / WebP"
                ),
                10.5,
                W::Regular,
                278.0,
            ),
            10.5,
            W::Regular,
            theme::GRAY,
            H::Left,
        );
        let (hover, press) = c.hover_t(&image);
        paint::chevron(c, 354.0, 69.0, 1.0, hover, press);
        if c.live && image.clicked() {
            self.show_image_tools();
            return;
        }

        let has_result = self.image_tools.latest_output().is_some();
        if has_result {
            let result = surface(
                c,
                [43.0, 102.0, 333.0, 22.0],
                "workbench-latest-result",
                false,
            );
            c.centered_text(
                56.0,
                113.0,
                crate::tr!("查看最新结果", "View latest result"),
                10.5,
                W::Semibold,
                theme::CYAN,
                H::Left,
            );
            c.centered_text(
                363.0,
                113.0,
                crate::tr!("预览与复制", "Preview and copy"),
                10.0,
                W::Regular,
                theme::GRAY,
                H::Right,
            );
            if c.live && result.clicked() {
                self.show_latest_image_result();
                return;
            }
        } else {
            c.centered_text(
                43.0,
                113.0,
                &c.fit(
                    crate::tr!(
                        "打开图片处理，导入或拖入一张图片开始",
                        "Open Image tools, then import or drop an image"
                    ),
                    10.5,
                    W::Regular,
                    333.0,
                ),
                10.5,
                W::Regular,
                theme::DIM,
                H::Left,
            );
        }

        for (x, kind, label, id) in [
            (
                43.0,
                Kind::Screenshot,
                crate::tr!("截图", "Screenshot"),
                "workbench-screenshot",
            ),
            (
                214.0,
                Kind::Recording,
                crate::tr!("录屏", "Record screen"),
                "workbench-recording",
            ),
        ] {
            let tool = if kind == Kind::Screenshot {
                &self.settings.screenshot_tool
            } else {
                &self.settings.recording_tool
            };
            let summary = tool.summary(kind);
            let capture = surface(c, [x, 130.0, 162.0, 36.0], id, false).on_hover_text(&summary);
            c.text(
                x + 12.0,
                144.0,
                label,
                12.0,
                W::Semibold,
                theme::WHITE,
                H::Left,
            );
            c.text(
                x + 12.0,
                159.0,
                &c.fit(&summary, 10.0, W::Regular, 138.0),
                10.0,
                W::Regular,
                theme::GRAY,
                H::Left,
            );
            if c.live && capture.clicked() {
                cmds.push(Cmd::SystemCapture(kind));
                return;
            }
        }

        let system = surface(
            c,
            [43.0, 172.0, 162.0, 44.0],
            "workbench-system-controls",
            false,
        );
        c.text(
            55.0,
            189.0,
            crate::tr!("系统控制", "System controls"),
            12.0,
            W::Semibold,
            theme::WHITE,
            H::Left,
        );
        c.text(
            55.0,
            207.0,
            crate::tr!("音量、亮度、Wi-Fi", "Volume, brightness, Wi-Fi"),
            10.0,
            W::Regular,
            theme::GRAY,
            H::Left,
        );
        if c.live && system.clicked() {
            self.controls.show(View::Home);
            return;
        }

        let pending = self.image_tools.pending();
        let failed = self
            .image_tools
            .rows
            .iter()
            .filter(|row| matches!(&row.status, TaskStatus::Failed(_)))
            .count();
        let task_status = if !pending && failed > 0 {
            crate::tr!("{failed} 项失败，查看原因", "{failed} failed; view details";)
        } else {
            self.image_tools.badge().unwrap_or_else(|| {
                if self.image_tools.rows.is_empty() {
                    crate::tr!("暂无任务", "No tasks yet").into()
                } else {
                    crate::tr!("任务已结束", "All tasks finished").into()
                }
            })
        };
        let tasks = surface(c, [214.0, 172.0, 162.0, 44.0], "workbench-tasks", false)
            .on_hover_text(&task_status);
        c.text(
            226.0,
            189.0,
            crate::tr!("任务中心", "Task center"),
            12.0,
            W::Semibold,
            theme::WHITE,
            H::Left,
        );
        if !self.image_tools.rows.is_empty() {
            c.text(
                364.0,
                189.0,
                &self.image_tools.rows.len().to_string(),
                11.0,
                W::Semibold,
                if pending { theme::CYAN } else { theme::GRAY },
                H::Right,
            );
        }
        c.text(
            226.0,
            207.0,
            &c.fit(&task_status, 10.0, W::Regular, 138.0),
            10.0,
            W::Regular,
            if pending { theme::CYAN } else { theme::GRAY },
            H::Left,
        );
        if c.live && tasks.clicked() {
            self.show_image_tasks();
            return;
        }

        self.draw_control_volume(c, env, cmds, 172.0);

        c.text(
            43.0,
            281.0,
            crate::tr!("快速跳转", "Quick access"),
            10.5,
            W::Regular,
            theme::DIM,
            H::Left,
        );
        let developer = self.workbench_developer_page();
        let shortcuts = [
            (
                developer.map(|(page, _)| page),
                developer.map_or(crate::tr!("开发 / AI", "Dev / AI"), |(_, label)| label),
                "workbench-developer",
            ),
            (
                Some(FOCUS_PAGE),
                crate::tr!("专注", "Focus"),
                "workbench-focus",
            ),
            (
                Some(SHELF_PAGE),
                crate::tr!("置物架", "Shelf"),
                "workbench-shelf",
            ),
            (
                Some(CALENDAR_PAGE),
                crate::tr!("日程", "Calendar"),
                "workbench-calendar",
            ),
        ];
        for (index, (page, label, id)) in shortcuts.into_iter().enumerate() {
            let enabled = page.is_some_and(|page| self.module_on(page));
            let x = 43.0 + index as f32 * 85.25;
            let shortcut = surface(c, [x, 290.0, 77.25, 34.0], id, false).on_hover_text(label);
            c.centered_text(
                x + 38.625,
                if enabled { 307.0 } else { 300.0 },
                &c.fit(label, 10.5, W::Semibold, 65.25),
                10.5,
                W::Semibold,
                if enabled { theme::WHITE } else { theme::GRAY },
                H::Center,
            );
            if !enabled {
                c.centered_text(
                    x + 38.625,
                    315.0,
                    crate::tr!("未启用", "Not enabled"),
                    9.0,
                    W::Regular,
                    theme::DIM,
                    H::Center,
                );
            }
            if c.live && shortcut.clicked() {
                if let Some(page) = page.filter(|_| enabled) {
                    self.show_page(page);
                } else if page.is_some() {
                    self.say(crate::tr!(
                        "{label}未启用，请在设置的页面管理中开启",
                        "{label} is disabled. Enable it in Settings > Pages";
                    ));
                } else {
                    self.say(crate::tr!(
                        "请在设置中启用 Codex 插件或 AI 额度页面",
                        "Enable the Codex plugin or AI Usage page in Settings"
                    ));
                }
                return;
            }
        }
    }
}
