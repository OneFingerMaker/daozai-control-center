//! 图片编辑和后台任务共享控制中心面板，不占用原页面编号。
use crate::{
    app::{App, Cmd},
    control_center::button,
    image_tasks::{
        ImageTasks, LoadedImage, OutputFormat, OutputImage, ProcessRequest, Redaction, Stage,
        TaskId, TaskResult, TaskStatus,
    },
    paint::{Card, H},
    system_controls::View,
    theme::{self, W},
};
use eframe::egui::{self, Color32, Pos2, Rect, TextureHandle, Vec2};
use std::{
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
};

pub(crate) const HEIGHT: f32 = 360.0;
const CANVAS: Rect = Rect::from_min_max(Pos2::new(43.0, 80.0), Pos2::new(376.0, 200.0));
const MAX_ROWS: usize = 24;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    Editor,
    Tasks,
    Result,
}

pub(crate) struct Row {
    pub id: TaskId,
    pub name: String,
    pub status: TaskStatus,
    pub seen: bool,
    pub cancel_requested: bool,
}

pub(crate) struct State {
    engine: Option<ImageTasks>,
    loading: Option<TaskId>,
    pub source: Option<Arc<LoadedImage>>,
    source_texture: Option<TextureHandle>,
    mask_texture: Option<TextureHandle>,
    pub redactions: Vec<Redaction>,
    drag_start: Option<Pos2>,
    zoom: f32,
    pan: Vec2,
    pub format: OutputFormat,
    pub quality: u8,
    size_index: usize,
    pub rows: Vec<Row>,
    pub tab: Tab,
    result: Option<(TaskId, OutputImage)>,
    result_texture: Option<TextureHandle>,
    copy_rx: Option<mpsc::Receiver<Result<(), String>>>,
    copy_name: Option<String>,
    pub message: Option<String>,
    first: usize,
}

impl Default for State {
    fn default() -> Self {
        Self {
            engine: None,
            loading: None,
            source: None,
            source_texture: None,
            mask_texture: None,
            redactions: Vec::new(),
            drag_start: None,
            zoom: 1.0,
            pan: Vec2::ZERO,
            format: OutputFormat::Png,
            quality: 80,
            size_index: 0,
            rows: Vec::new(),
            tab: Tab::Editor,
            result: None,
            result_texture: None,
            copy_rx: None,
            copy_name: None,
            message: None,
            first: 0,
        }
    }
}

pub(crate) fn supported_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["png", "jpg", "jpeg", "webp"]
                .iter()
                .any(|v| ext.eq_ignore_ascii_case(v))
        })
}

fn filename(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
fn bytes(value: u64) -> String {
    if value < 1024 {
        format!("{value} B")
    } else if value < 1024 * 1024 {
        format!("{:.1} KB", value as f64 / 1024.0)
    } else {
        format!("{:.2} MB", value as f64 / (1024.0 * 1024.0))
    }
}
fn note(c: &Card, y: f32, text: &str, color: Color32) {
    c.text(
        43.0,
        y,
        &c.fit(text, 10.5, W::Regular, 333.0),
        10.5,
        W::Regular,
        color,
        H::Left,
    );
    c.hit(43.0, y - 12.0, 333.0, 16.0, ("image-note", y.to_bits()))
        .on_hover_text(text);
}
fn texture(ctx: &egui::Context, name: &str, pixels: &image::RgbaImage) -> TextureHandle {
    ctx.load_texture(
        name,
        egui::ColorImage::from_rgba_unmultiplied(
            [pixels.width() as usize, pixels.height() as usize],
            pixels.as_raw(),
        ),
        egui::TextureOptions::LINEAR,
    )
}

impl State {
    fn engine(&mut self) -> &ImageTasks {
        self.engine.get_or_insert_with(ImageTasks::new)
    }
    pub(crate) fn pending(&self) -> bool {
        self.loading.is_some()
            || self.copy_rx.is_some()
            || self.engine.as_ref().is_some_and(ImageTasks::has_pending)
    }
    pub(crate) fn badge(&self) -> Option<String> {
        let active = self
            .rows
            .iter()
            .filter(|row| !row.status.is_terminal())
            .count()
            + usize::from(self.loading.is_some())
            + usize::from(self.copy_rx.is_some());
        if active > 0 {
            let phase = self
                .rows
                .iter()
                .find_map(|row| match row.status {
                    TaskStatus::Running { stage, .. } => Some(match stage {
                        Stage::Reading => crate::tr!("读取", "Read"),
                        Stage::Decoding => crate::tr!("解码", "Dec"),
                        Stage::Preview => crate::tr!("预览", "View"),
                        Stage::Redacting => crate::tr!("打码", "Mask"),
                        Stage::Resizing => crate::tr!("缩放", "Size"),
                        Stage::Encoding => crate::tr!("编码", "Enc"),
                        Stage::Saving => crate::tr!("保存", "Save"),
                    }),
                    _ => None,
                })
                .unwrap_or_else(|| {
                    if self.loading.is_some() {
                        crate::tr!("读图", "Load")
                    } else if self.copy_rx.is_some() {
                        crate::tr!("复制", "Copy")
                    } else {
                        crate::tr!("排队", "Wait")
                    }
                });
            return Some(format!("{phase} {active}"));
        }
        let unread = self
            .rows
            .iter()
            .filter(|row| row.status.is_terminal() && !row.seen)
            .count();
        (unread > 0).then(|| crate::tr!("结果 {unread}", "Done {unread}";).into())
    }
    fn reset_view(&mut self) {
        self.drag_start = None;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
    }
    fn phase_progress(&self) -> Option<f32> {
        self.rows.iter().find_map(|row| match row.status {
            TaskStatus::Running {
                progress: Some(progress),
                ..
            } => Some(progress.clamp(0.0, 1.0)),
            _ => None,
        })
    }
    pub(crate) fn cancel_drag(&mut self) {
        self.drag_start = None;
    }
    fn load(&mut self, path: PathBuf) -> Result<(), String> {
        if let Some(old) = self.loading.take() {
            self.engine().cancel(old);
        }
        let id = self.engine().submit_load(path)?;
        self.loading = Some(id);
        self.tab = Tab::Editor;
        self.message = None;
        self.reset_view();
        Ok(())
    }
    fn submit(&mut self) -> Result<(), String> {
        let source = self
            .source
            .clone()
            .ok_or_else(|| crate::tr!("请先导入图片", "Import an image first").to_owned())?;
        let request = ProcessRequest {
            source: source.clone(),
            redactions: self.redactions.clone(),
            format: self.format,
            jpeg_quality: self.quality,
            max_edge: [None, Some(1920), Some(1280), Some(640)][self.size_index],
        };
        let id = self.engine().submit_process(request)?;
        self.rows.push(Row {
            id,
            name: filename(&source.source_path),
            status: TaskStatus::Queued,
            seen: false,
            cancel_requested: false,
        });
        self.trim_rows();
        self.first = self.rows.len().saturating_sub(4);
        self.tab = Tab::Tasks;
        self.message = None;
        Ok(())
    }
    fn trim_rows(&mut self) {
        while self.rows.len() > MAX_ROWS {
            let Some(index) = self.rows.iter().position(|row| row.status.is_terminal()) else {
                break;
            };
            let id = self.rows.remove(index).id;
            if let Some(engine) = &self.engine {
                engine.forget(id);
            }
        }
    }
    fn select_result(&mut self, index: usize) {
        if let TaskStatus::Success(TaskResult::Processed(result)) = &self.rows[index].status {
            self.result = Some((self.rows[index].id, result.clone()));
            self.result_texture = None;
            self.tab = Tab::Result;
        }
        self.rows[index].seen = true;
        self.message = None;
    }
    fn clear_finished(&mut self) {
        if let Some(engine) = &self.engine {
            for row in self.rows.iter().filter(|row| row.status.is_terminal()) {
                engine.forget(row.id);
            }
        }
        self.rows.retain(|row| !row.status.is_terminal());
        self.first = self.first.min(self.rows.len().saturating_sub(4));
        self.message = Some(
            crate::tr!(
                "已清理记录，结果文件保留",
                "History cleared; result files kept"
            )
            .into(),
        );
    }
    fn copy_result(&mut self, path: PathBuf) {
        if self.copy_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let name = filename(&path);
        match std::thread::Builder::new()
            .name("daozai-image-copy".into())
            .spawn(move || {
                let _ = tx.send(crate::image_task_platform::copy_image(&path));
            }) {
            Ok(_) => {
                self.copy_rx = Some(rx);
                self.copy_name = Some(name.clone());
                self.message = Some(crate::tr!("正在复制：{name}", "Copying: {name}";));
            }
            Err(error) => {
                self.message = Some(format!(
                    "{}：{error}",
                    crate::tr!("无法启动复制", "Could not start copying")
                ))
            }
        }
    }
}

impl App {
    pub fn show_image_tools(&mut self) {
        self.show_control_center();
        self.controls.show(View::Images);
        self.image_tools.tab = Tab::Editor;
    }
    pub(crate) fn show_image_tasks(&mut self) {
        self.show_image_tools();
        self.image_tools.tab = Tab::Tasks;
        for row in &mut self.image_tools.rows {
            row.seen = true;
        }
    }
    pub(crate) fn image_drop_active(&self) -> bool {
        self.control_center_open && self.controls.view == View::Images
    }
    pub fn import_image_files(&mut self, files: Vec<PathBuf>) {
        if files.is_empty() {
            return;
        }
        if files.len() != 1 {
            self.say(crate::tr!(
                "每次编辑一张图片，请单独拖入；可将多个处理任务加入队列",
                "Import one image at a time; multiple processing jobs can be queued"
            ));
            return;
        }
        let path = files.into_iter().next().unwrap();
        if !supported_path(&path) {
            self.say(crate::tr!(
                "请选择 PNG、JPEG 或 WebP 图片",
                "Choose a PNG, JPEG or WebP image"
            ));
            return;
        }
        self.show_image_tools();
        if let Err(error) = self.image_tools.load(path) {
            self.image_tools.message = Some(error);
        }
    }
    pub(crate) fn poll_image_tasks(&mut self, ctx: &egui::Context) {
        let state = &mut self.image_tools;
        if let Some(id) = state.loading {
            if let Some(snapshot) = state.engine.as_ref().and_then(|engine| engine.snapshot(id)) {
                match snapshot.status {
                    TaskStatus::Success(TaskResult::Loaded(source)) => {
                        state.source_texture =
                            Some(texture(ctx, "image-source-preview", &source.preview));
                        state.source = Some(source);
                        state.redactions.clear();
                        state.reset_view();
                        state.loading = None;
                        state.engine.as_ref().unwrap().forget(id);
                    }
                    TaskStatus::Failed(error) => {
                        state.message = Some(error);
                        state.loading = None;
                        state.engine.as_ref().unwrap().forget(id);
                    }
                    TaskStatus::Cancelled => {
                        state.loading = None;
                        state.engine.as_ref().unwrap().forget(id);
                    }
                    _ => {}
                }
            } else {
                state.loading = None;
                state.message = Some(
                    crate::tr!(
                        "图片读取记录已过期，请重新导入",
                        "Image load expired; import it again"
                    )
                    .into(),
                );
            }
        }
        if let Some(engine) = &state.engine {
            for row in &mut state.rows {
                if let Some(snapshot) = engine.snapshot(row.id) {
                    if !row.status.is_terminal() && snapshot.status.is_terminal() {
                        row.seen = false;
                    }
                    row.status = snapshot.status;
                    row.cancel_requested = snapshot.cancel_requested;
                } else if !row.status.is_terminal() {
                    row.status = TaskStatus::Failed(
                        crate::tr!(
                            "任务记录已过期，请重新提交",
                            "Task expired; submit it again"
                        )
                        .into(),
                    );
                    row.seen = false;
                }
            }
        }
        if let Some(rx) = &state.copy_rx {
            let outcome = match rx.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(crate::tr!(
                    "复制未完成，请重试",
                    "Copy did not finish; try again"
                )
                .into())),
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(outcome) = outcome {
                state.copy_rx = None;
                let name = state.copy_name.take().unwrap_or_default();
                state.message = Some(match outcome {
                    Ok(()) => {
                        crate::tr!("已复制图片和文件：{name}", "Image and file copied: {name}";)
                    }
                    Err(error) => format!("{name}：{error}"),
                });
            }
        }
    }

    pub(crate) fn draw_image_task_badge(&mut self, c: &Card, x: f32, y: f32, vertical: bool) {
        let Some(label) = self.image_tools.badge() else {
            return;
        };
        c.text(
            x,
            y + 4.0,
            &c.fit(
                &label,
                10.0,
                W::Semibold,
                if vertical { 34.0 } else { 48.0 },
            ),
            10.0,
            W::Semibold,
            theme::CYAN,
            H::Center,
        );
        if let Some(progress) = self.image_tools.phase_progress() {
            let width = if vertical { 28.0 } else { 44.0 };
            c.fill(x - width / 2.0, y + 9.0, width, 2.0, 1.0, theme::DIM);
            c.fill(
                x - width / 2.0,
                y + 9.0,
                width * progress,
                2.0,
                1.0,
                theme::CYAN,
            );
        }
        if c.hit(
            x - if vertical { 17.0 } else { 25.0 },
            y - 12.0,
            if vertical { 34.0 } else { 50.0 },
            26.0,
            "image-task-badge",
        )
        .on_hover_text(crate::tr!(
            "查看后台任务与处理结果",
            "View background jobs and results"
        ))
        .clicked()
        {
            self.show_image_tasks();
        }
    }

    pub(crate) fn draw_image_tools(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        self.controls.editing = self.image_tools.drag_start.is_some();
        for (x, width, tab, label, id) in [
            (
                43.0,
                103.0,
                Tab::Editor,
                crate::tr!("编辑", "Edit"),
                "image-tab-editor",
            ),
            (
                154.0,
                103.0,
                Tab::Tasks,
                crate::tr!("任务", "Jobs"),
                "image-tab-tasks",
            ),
        ] {
            if button(c, x, 40.0, width, label, id, true) {
                self.image_tools.tab = tab;
                self.image_tools.message = None;
                self.image_tools.reset_view();
                if tab == Tab::Tasks {
                    for row in &mut self.image_tools.rows {
                        row.seen = true;
                    }
                }
            }
            if self.image_tools.tab == tab {
                c.stroke(x, 40.0, width, 25.0, 7.0, 1.0, theme::CYAN);
            }
        }
        if button(
            c,
            265.0,
            40.0,
            111.0,
            crate::tr!("导入图片", "Import image"),
            "image-import",
            true,
        ) {
            cmds.push(Cmd::ChooseImage);
        }
        match self.image_tools.tab {
            Tab::Editor => self.draw_image_editor(c),
            Tab::Tasks => self.draw_image_jobs(c),
            Tab::Result => self.draw_image_result(c, cmds),
        }
    }

    fn draw_image_editor(&mut self, c: &Card) {
        let state = &mut self.image_tools;
        let source = state.source.clone();
        if let Some(source) = &source {
            note(
                c,
                77.0,
                &format!(
                    "{} · {} × {} · {}",
                    filename(&source.source_path),
                    source.width,
                    source.height,
                    bytes(source.source_size)
                ),
                theme::GRAY,
            );
        }
        let canvas = c.clipped(CANVAS.left(), CANVAS.top(), CANVAS.width(), CANVAS.height());
        canvas.fill(
            CANVAS.left(),
            CANVAS.top(),
            CANVAS.width(),
            CANVAS.height(),
            6.0,
            Color32::from_gray(38),
        );
        if let (Some(source), Some(texture)) = (&source, &state.source_texture) {
            // Image textures bypass skin recolouring; the redaction preview must
            // retain the exact opaque black used by the output encoder.
            let ink = state
                .mask_texture
                .get_or_insert_with(|| {
                    c.ui.ctx().load_texture(
                        "image-redaction-ink",
                        egui::ColorImage::new([1, 1], Color32::BLACK),
                        egui::TextureOptions::NEAREST,
                    )
                })
                .id();
            let hit = canvas.hit_drag(
                CANVAS.left(),
                CANVAS.top(),
                CANVAS.width(),
                CANVAS.height(),
                "image-redaction-canvas",
            );
            if hit.hovered() && c.live {
                let delta = c.ui.input(|i| i.raw_scroll_delta.y);
                if delta != 0.0 {
                    state.zoom = (state.zoom * (delta * 0.004).exp()).clamp(1.0, 12.0);
                }
                if c.ui.input(|i| i.pointer.secondary_down()) {
                    state.pan += c.ui.input(|i| i.pointer.delta()) / c.s;
                }
            }
            let scale = (CANVAS.width() / source.width as f32)
                .min(CANVAS.height() / source.height as f32)
                * state.zoom;
            let size = Vec2::new(source.width as f32, source.height as f32) * scale;
            state.pan.x = state.pan.x.clamp(
                -(size.x - CANVAS.width()).max(0.0) / 2.0,
                (size.x - CANVAS.width()).max(0.0) / 2.0,
            );
            state.pan.y = state.pan.y.clamp(
                -(size.y - CANVAS.height()).max(0.0) / 2.0,
                (size.y - CANVAS.height()).max(0.0) / 2.0,
            );
            let origin = CANVAS.center() + state.pan - size / 2.0;
            canvas.painter.image(
                texture.id(),
                c.rect(origin.x, origin.y, size.x, size.y),
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            let image_rect = Rect::from_min_size(origin, size);
            for redact in &state.redactions {
                canvas.painter.image(
                    ink,
                    c.rect(
                        origin.x + redact.x as f32 * scale,
                        origin.y + redact.y as f32 * scale,
                        redact.width as f32 * scale,
                        redact.height as f32 * scale,
                    ),
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            if c.live && state.loading.is_none() {
                if hit.drag_started_by(egui::PointerButton::Primary) {
                    state.drag_start =
                        c.ui.input(|i| i.pointer.press_origin())
                            .map(|point| c.to_local(point))
                            .filter(|point| image_rect.contains(*point));
                }
                if let (Some(start), Some(end)) = (
                    state.drag_start,
                    c.ui.input(|i| i.pointer.interact_pos())
                        .map(|point| c.to_local(point)),
                ) {
                    let selection = Rect::from_two_pos(start, end).intersect(image_rect);
                    if selection.is_positive() {
                        canvas.painter.image(
                            ink,
                            c.rect(
                                selection.left(),
                                selection.top(),
                                selection.width(),
                                selection.height(),
                            ),
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                    if hit.drag_stopped_by(egui::PointerButton::Primary) {
                        if let Some(redaction) =
                            pixel_redaction(selection, image_rect, source.width, source.height)
                        {
                            if state.redactions.len() < 256 {
                                state.redactions.push(redaction);
                            } else {
                                state.message = Some(
                                    crate::tr!(
                                        "最多添加 256 个遮挡区域",
                                        "Up to 256 redaction areas"
                                    )
                                    .into(),
                                );
                            }
                        }
                        state.drag_start = None;
                    }
                }
                if !c.ui.input(|i| i.pointer.primary_down()) {
                    state.drag_start = None;
                }
            }
        } else {
            canvas.text(
                209.5,
                140.0,
                crate::tr!(
                    "拖入一张 PNG / JPEG / WebP 图片",
                    "Drop one PNG / JPEG / WebP image"
                ),
                11.0,
                W::Semibold,
                theme::GRAY,
                H::Center,
            );
        }
        if state.loading.is_some() {
            canvas.text(
                209.5,
                185.0,
                crate::tr!("正在后台读取图片…", "Loading image in background…"),
                11.0,
                W::Bold,
                theme::CYAN,
                H::Center,
            );
        }
        for (x, width, label, id) in [
            (43.0, 72.0, crate::tr!("撤销", "Undo"), "image-undo"),
            (123.0, 72.0, crate::tr!("清空打码", "Clear"), "image-clear"),
            (203.0, 72.0, crate::tr!("适应", "Fit"), "image-fit"),
            (
                283.0,
                93.0,
                crate::tr!("关闭图片", "Close image"),
                "image-close",
            ),
        ] {
            if button(
                c,
                x,
                207.0,
                width,
                label,
                id,
                source.is_some() || state.loading.is_some(),
            ) {
                match id {
                    "image-undo" => {
                        state.redactions.pop();
                    }
                    "image-clear" => state.redactions.clear(),
                    "image-fit" => state.reset_view(),
                    _ => {
                        if let Some(id) = state.loading.take() {
                            state.engine().cancel(id);
                        }
                        state.source = None;
                        state.source_texture = None;
                        state.redactions.clear();
                        state.reset_view();
                    }
                }
            }
        }
        for (i, format) in [OutputFormat::Png, OutputFormat::Jpeg, OutputFormat::WebP]
            .into_iter()
            .enumerate()
        {
            let x = 43.0 + i as f32 * 113.0;
            if button(
                c,
                x,
                239.0,
                107.0,
                format.label(),
                ("image-format", i),
                true,
            ) {
                state.format = format;
            }
            if state.format == format {
                c.stroke(x, 239.0, 107.0, 25.0, 7.0, 1.0, theme::CYAN);
            }
        }
        if state.format == OutputFormat::Jpeg {
            c.text(
                43.0,
                287.0,
                &format!("{} {}", crate::tr!("质量", "Quality"), state.quality),
                11.0,
                W::Regular,
                theme::GRAY,
                H::Left,
            );
            let r = c.hit_drag(108.0, 270.0, 89.0, 25.0, "image-quality");
            if c.live && (r.clicked() || r.dragged()) {
                if let Some(point) = r.interact_pointer_pos() {
                    state.quality = (((c.to_local(point).x - 108.0) / 89.0 * 99.0).round() as i32
                        + 1)
                    .clamp(1, 100) as u8;
                }
            }
            c.fill(108.0, 281.0, 89.0, 3.0, 1.0, theme::DIM);
            c.circle(
                108.0 + (state.quality - 1) as f32 / 99.0 * 89.0,
                282.5,
                4.0,
                theme::CYAN,
            );
        } else {
            c.text(
                43.0,
                287.0,
                crate::tr!("无损编码", "Lossless encoding"),
                11.0,
                W::Regular,
                theme::GRAY,
                H::Left,
            );
        }
        let edge = [crate::tr!("原尺寸", "Original"), "1920", "1280", "640"][state.size_index];
        if button(
            c,
            214.0,
            270.0,
            162.0,
            &format!("{} · {edge}", crate::tr!("最长边", "Max edge")),
            "image-max-edge",
            true,
        ) {
            state.size_index = (state.size_index + 1) % 4;
        }
        if button(
            c,
            43.0,
            300.0,
            333.0,
            crate::tr!("开始处理 · 加入任务", "Process · add to jobs"),
            "image-process",
            source.is_some() && state.loading.is_none(),
        ) {
            if let Err(error) = state.submit() {
                state.message = Some(error);
            }
        }
        note(
            c,
            336.0,
            state.message.as_deref().unwrap_or(crate::tr!(
                "拖框打码 · 滚轮放大 · 右键拖动平移",
                "Drag to redact · wheel to zoom · right-drag to pan"
            )),
            theme::GRAY,
        );
    }

    fn draw_image_jobs(&mut self, c: &Card) {
        let state = &mut self.image_tools;
        note(
            c,
            78.0,
            crate::tr!(
                "后台串行处理，收起或切页后继续",
                "Runs in background when collapsed or on another page"
            ),
            theme::GRAY,
        );
        let mut action = None;
        for (offset, index) in (state.first..state.rows.len().min(state.first + 4)).enumerate() {
            let row = &state.rows[index];
            let y = 88.0 + offset as f32 * 52.0;
            c.fill(43.0, y, 333.0, 46.0, 6.0, Color32::from_white_alpha(12));
            c.text(
                51.0,
                y + 15.0,
                &c.fit(
                    &format!("#{} {}", row.id, row.name),
                    11.0,
                    W::Semibold,
                    245.0,
                ),
                11.0,
                W::Semibold,
                theme::WHITE,
                H::Left,
            );
            let (label, color, button_label) = match &row.status {
                TaskStatus::Queued => (
                    crate::tr!("排队中", "Queued").to_owned(),
                    theme::GRAY,
                    crate::tr!("取消", "Cancel"),
                ),
                TaskStatus::Running { stage, progress } => {
                    let label = if row.cancel_requested {
                        crate::tr!(
                            "取消中，等待当前阶段结束",
                            "Cancelling after the current stage"
                        )
                        .into()
                    } else if let Some(progress) = progress {
                        format!(
                            "{} · {:.0}%",
                            stage.label(),
                            progress.clamp(0.0, 1.0) * 100.0
                        )
                    } else {
                        format!("{}…", stage.label())
                    };
                    (label, theme::CYAN, crate::tr!("取消", "Cancel"))
                }
                TaskStatus::Success(TaskResult::Processed(output)) => (
                    format!(
                        "{} · {} · {} × {}",
                        crate::tr!("完成", "Done"),
                        bytes(output.size),
                        output.width,
                        output.height
                    ),
                    theme::CYAN,
                    crate::tr!("查看", "View"),
                ),
                TaskStatus::Failed(error) => {
                    (error.clone(), theme::RED, crate::tr!("重试", "Retry"))
                }
                TaskStatus::Cancelled => (
                    crate::tr!("已取消", "Cancelled").into(),
                    theme::GRAY,
                    crate::tr!("重试", "Retry"),
                ),
                _ => (
                    crate::tr!("已读取", "Loaded").into(),
                    theme::GRAY,
                    crate::tr!("查看", "View"),
                ),
            };
            c.text(
                51.0,
                y + 34.0,
                &c.fit(&label, 10.0, W::Regular, 245.0),
                10.0,
                W::Regular,
                color,
                H::Left,
            );
            c.hit(49.0, y + 18.0, 245.0, 24.0, ("image-job-detail", row.id))
                .on_hover_text(&label);
            if button(
                c,
                304.0,
                y + 10.0,
                64.0,
                button_label,
                ("image-job-action", row.id),
                row.status.is_terminal() || !row.cancel_requested,
            ) {
                action = Some(index);
            }
        }
        if state.rows.is_empty() {
            note(
                c,
                145.0,
                crate::tr!(
                    "编辑图片后点击“开始处理”创建任务",
                    "Edit an image, then choose Process to create a job"
                ),
                theme::GRAY,
            );
        }
        if let Some(index) = action {
            let id = state.rows[index].id;
            match &state.rows[index].status {
                TaskStatus::Success(_) => state.select_result(index),
                TaskStatus::Failed(_) | TaskStatus::Cancelled => match state.engine().retry(id) {
                    Ok(new) => {
                        state.rows.push(Row {
                            id: new,
                            name: state.rows[index].name.clone(),
                            status: TaskStatus::Queued,
                            seen: false,
                            cancel_requested: false,
                        });
                        state.trim_rows();
                        state.first = state.rows.len().saturating_sub(4);
                    }
                    Err(error) => state.message = Some(error),
                },
                _ => {
                    state.engine().cancel(id);
                }
            }
        }
        if button(
            c,
            43.0,
            300.0,
            75.0,
            crate::tr!("上一页", "Previous"),
            "image-jobs-prev",
            state.first > 0,
        ) {
            state.first = state.first.saturating_sub(4);
        }
        if button(
            c,
            126.0,
            300.0,
            75.0,
            crate::tr!("下一页", "Next"),
            "image-jobs-next",
            state.first + 4 < state.rows.len(),
        ) {
            state.first += 4;
        }
        if button(
            c,
            209.0,
            300.0,
            167.0,
            crate::tr!("清理已结束记录", "Clear finished jobs"),
            "image-jobs-clear",
            state.rows.iter().any(|row| row.status.is_terminal()),
        ) {
            state.clear_finished();
        }
        note(
            c,
            336.0,
            state.message.as_deref().unwrap_or(crate::tr!(
                "编码只显示阶段，不估算虚假百分比",
                "Encoding shows its stage without an estimated percentage"
            )),
            theme::GRAY,
        );
    }

    fn draw_image_result(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        let state = &mut self.image_tools;
        let Some((id, output)) = state.result.clone() else {
            state.tab = Tab::Tasks;
            return;
        };
        if state.result_texture.is_none() {
            state.result_texture =
                Some(texture(c.ui.ctx(), "image-output-preview", &output.preview));
        }
        note(
            c,
            78.0,
            &format!(
                "#{} · {} · {} × {} · {}",
                id,
                output.format.label(),
                output.width,
                output.height,
                bytes(output.size)
            ),
            theme::GRAY,
        );
        let width = output.preview.width() as f32;
        let height = output.preview.height() as f32;
        let scale = (333.0 / width).min(142.0 / height);
        let size = Vec2::new(width, height) * scale;
        let pos = Pos2::new(209.5, 155.0) - size / 2.0;
        c.painter.image(
            state.result_texture.as_ref().unwrap().id(),
            c.rect(pos.x, pos.y, size.x, size.y),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        note(c, 240.0, &filename(&output.path), theme::GRAY);
        if button(
            c,
            43.0,
            254.0,
            162.0,
            crate::tr!("复制图片", "Copy image"),
            "image-result-copy",
            state.copy_rx.is_none(),
        ) {
            state.copy_result(output.path.clone());
        }
        if button(
            c,
            214.0,
            254.0,
            162.0,
            crate::tr!("打开结果", "Open result"),
            "image-result-open",
            true,
        ) {
            cmds.push(Cmd::Open(output.path.clone()));
        }
        if button(
            c,
            43.0,
            286.0,
            162.0,
            crate::tr!("定位文件", "Show in folder"),
            "image-result-reveal",
            true,
        ) {
            cmds.push(Cmd::Reveal(output.path.clone()));
        }
        if button(
            c,
            214.0,
            286.0,
            162.0,
            crate::tr!("继续编辑结果", "Edit result"),
            "image-result-edit",
            true,
        ) {
            if let Err(error) = state.load(output.path.clone()) {
                state.message = Some(error);
            }
        }
        note(
            c,
            336.0,
            state.message.as_deref().unwrap_or(crate::tr!(
                "这是实际编码结果预览，原文件保留",
                "Preview of the encoded result; original file kept"
            )),
            theme::GRAY,
        );
    }
}

/// 屏幕框选向外取整，按原像素坐标打码，缩放显示不影响实际遮挡范围。
pub(crate) fn pixel_redaction(
    selection: Rect,
    image: Rect,
    width: u32,
    height: u32,
) -> Option<Redaction> {
    let selection = selection.intersect(image);
    if !selection.is_positive() || !image.is_positive() {
        return None;
    }
    let x = ((selection.left() - image.left()) / image.width() * width as f32)
        .floor()
        .clamp(0.0, width as f32) as u32;
    let y = ((selection.top() - image.top()) / image.height() * height as f32)
        .floor()
        .clamp(0.0, height as f32) as u32;
    let right = ((selection.right() - image.left()) / image.width() * width as f32)
        .ceil()
        .clamp(x as f32, width as f32) as u32;
    let bottom = ((selection.bottom() - image.top()) / image.height() * height as f32)
        .ceil()
        .clamp(y as f32, height as f32) as u32;
    (right > x && bottom > y).then_some(Redaction {
        x,
        y,
        width: right - x,
        height: bottom - y,
    })
}
