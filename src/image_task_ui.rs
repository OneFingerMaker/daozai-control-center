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
const MAX_ROWS: usize = 24;
const MAX_UNDO: usize = 64;
const MAX_EDGES: [Option<u32>; 4] = [None, Some(1920), Some(1280), Some(640)];

pub(crate) fn source_canvas() -> Rect {
    Rect::from_min_max(Pos2::new(43.0, 80.0), Pos2::new(376.0, 240.0))
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    Editor,
    Export,
    Tasks,
    Result,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Preset {
    #[default]
    Archive,
    Share,
    Web,
}

impl Preset {
    const ALL: [Self; 3] = [Self::Archive, Self::Share, Self::Web];

    fn label(self) -> &'static str {
        match self {
            Self::Archive => crate::tr!("清晰留存", "Keep detail"),
            Self::Share => crate::tr!("日常分享", "Daily sharing"),
            Self::Web => crate::tr!("网页无损", "Lossless web"),
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Archive => crate::tr!("PNG · 原尺寸", "PNG · original"),
            Self::Share => "JPEG 80 · 1920",
            Self::Web => "WebP · 1280",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum JobFilter {
    #[default]
    All,
    Active,
    Completed,
    Problems,
}

impl JobFilter {
    const ALL: [Self; 4] = [Self::All, Self::Active, Self::Completed, Self::Problems];

    fn label(self) -> &'static str {
        match self {
            Self::All => crate::tr!("全部", "All"),
            Self::Active => crate::tr!("进行中", "Active"),
            Self::Completed => crate::tr!("已完成", "Done"),
            Self::Problems => crate::tr!("异常", "Issues"),
        }
    }

    fn accepts(self, status: &TaskStatus) -> bool {
        match self {
            Self::All => true,
            Self::Active => !status.is_terminal(),
            Self::Completed => matches!(status, TaskStatus::Success(_)),
            Self::Problems => matches!(status, TaskStatus::Failed(_) | TaskStatus::Cancelled),
        }
    }
}

pub(crate) struct Row {
    pub id: TaskId,
    pub name: String,
    pub summary: String,
    pub status: TaskStatus,
    pub seen: bool,
    pub cancel_requested: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyState {
    Copying,
    Copied,
    Failed,
}

struct CopyFeedback {
    path: PathBuf,
    message: String,
    state: CopyState,
}

#[derive(Clone)]
enum Detail {
    Task(TaskId),
    Feedback(String),
}

enum DiscardAction {
    Close,
    Load(PathBuf),
}

pub(crate) struct State {
    engine: Option<ImageTasks>,
    loading: Option<TaskId>,
    loading_path: Option<PathBuf>,
    pub source: Option<Arc<LoadedImage>>,
    source_texture: Option<TextureHandle>,
    mask_texture: Option<TextureHandle>,
    pub redactions: Vec<Redaction>,
    undo: Vec<Vec<Redaction>>,
    discard: Option<DiscardAction>,
    drag_start: Option<Pos2>,
    zoom: f32,
    pan: Vec2,
    pub format: OutputFormat,
    pub quality: u8,
    size_index: usize,
    preset: Option<Preset>,
    pub rows: Vec<Row>,
    pub tab: Tab,
    pub(crate) return_view: View,
    keyboard_active: bool,
    keyboard_focus_requested: bool,
    latest_success: Option<(TaskId, OutputImage)>,
    result: Option<(TaskId, OutputImage)>,
    result_texture: Option<TextureHandle>,
    copy_rx: Option<mpsc::Receiver<Result<(), String>>>,
    copy_path: Option<PathBuf>,
    copy_feedback: Vec<CopyFeedback>,
    pub message: Option<String>,
    first: usize,
    filter: JobFilter,
    detail: Option<Detail>,
    detail_scroll: f32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            engine: None,
            loading: None,
            loading_path: None,
            source: None,
            source_texture: None,
            mask_texture: None,
            redactions: Vec::new(),
            undo: Vec::new(),
            discard: None,
            drag_start: None,
            zoom: 1.0,
            pan: Vec2::ZERO,
            format: OutputFormat::Png,
            quality: 80,
            size_index: 0,
            preset: Some(Preset::Archive),
            rows: Vec::new(),
            tab: Tab::Editor,
            return_view: View::Home,
            keyboard_active: false,
            keyboard_focus_requested: false,
            latest_success: None,
            result: None,
            result_texture: None,
            copy_rx: None,
            copy_path: None,
            copy_feedback: Vec::new(),
            message: None,
            first: 0,
            filter: JobFilter::All,
            detail: None,
            detail_scroll: 0.0,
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
fn load_error(path: &Path, error: &str) -> String {
    let name = filename(path);
    crate::tr!("读取失败：{name} · {error}", "Could not load {name}: {error}";)
}

fn job_presentation(row: &Row) -> (String, Color32, &'static str) {
    match &row.status {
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
        TaskStatus::Failed(error) => (error.clone(), theme::RED, crate::tr!("重试", "Retry")),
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
    }
}

/// One clipped reading area serves task details and feedback without changing the view.
fn detail_text(c: &Card, text: &str, scroll: &mut f32, keyboard_active: bool) {
    let area = c.rect(43.0, 80.0, 333.0, 211.0);
    c.fill(43.0, 80.0, 333.0, 211.0, 6.0, Color32::from_white_alpha(12));
    let response = c.hit_drag(43.0, 80.0, 333.0, 211.0, "image-detail-scroll");
    if c.live && (response.clicked() || response.dragged()) {
        response.request_focus();
    }
    let galley = c.painter.layout(
        crate::rtl_text::display(text).into_owned(),
        c.font(11.0, W::Regular),
        theme::WHITE,
        311.0 * c.s,
    );
    let maximum = (galley.size().y / c.s - 195.0).max(0.0);
    if c.live && response.hovered() {
        *scroll -= c.ui.input(|input| input.raw_scroll_delta.y) / c.s;
    }
    if c.live && response.dragged() {
        *scroll -= response.drag_delta().y / c.s;
    }
    if c.live && keyboard_active && c.ui.input(|input| input.focused) {
        let mut handled = false;
        c.ui.input_mut(|input| {
            for (key, delta) in [
                (egui::Key::ArrowDown, 24.0),
                (egui::Key::ArrowUp, -24.0),
                (egui::Key::PageDown, 175.0),
                (egui::Key::PageUp, -175.0),
            ] {
                if input.consume_key(egui::Modifiers::NONE, key) {
                    *scroll += delta;
                    handled = true;
                }
            }
            if input.consume_key(egui::Modifiers::NONE, egui::Key::Home) {
                *scroll = 0.0;
                handled = true;
            }
            if input.consume_key(egui::Modifiers::NONE, egui::Key::End) {
                *scroll = maximum;
                handled = true;
            }
        });
        if handled {
            response.request_focus();
        }
    }
    if c.live && response.has_focus() {
        c.ui.ctx().memory_mut(|memory| {
            memory.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    vertical_arrows: true,
                    ..Default::default()
                },
            )
        });
    }
    *scroll = scroll.clamp(0.0, maximum);
    c.painter
        .with_clip_rect(area.intersect(c.painter.clip_rect()))
        .galley(c.pos(51.0, 88.0 - *scroll), galley, theme::WHITE);
    if maximum > 0.0 {
        let thumb_height = (195.0 * 195.0 / (maximum + 195.0)).max(18.0);
        c.fill(370.0, 88.0, 3.0, 195.0, 1.5, theme::DIM.gamma_multiply(0.3));
        c.fill(
            370.0,
            88.0 + (195.0 - thumb_height) * *scroll / maximum,
            3.0,
            thumb_height,
            1.5,
            theme::GRAY,
        );
    }
}

fn texture(ctx: &egui::Context, name: &str, pixels: &image::RgbaImage) -> TextureHandle {
    let texture = ctx.load_texture(
        name,
        egui::ColorImage::from_rgba_unmultiplied(
            [pixels.width() as usize, pixels.height() as usize],
            pixels.as_raw(),
        ),
        egui::TextureOptions::LINEAR,
    );
    crate::skin_paint::mark_colored(texture.id());
    texture
}

fn primary_button(c: &Card, y: f32, label: &str, id: &'static str, enabled: bool) -> bool {
    if enabled {
        c.fill(43.0, y, 333.0, 25.0, 7.0, theme::CYAN.gamma_multiply(0.22));
    }
    let clicked = button(c, 43.0, y, 333.0, label, id, enabled);
    if enabled {
        c.stroke(43.0, y, 333.0, 25.0, 7.0, 1.0, theme::CYAN);
    }
    clicked
}

fn preset_buttons(c: &Card, state: &mut State, y: f32, height: f32) {
    for (index, preset) in Preset::ALL.into_iter().enumerate() {
        let x = 43.0 + index as f32 * 113.0;
        let response = c
            .hit(x, y, 107.0, height, ("image-preset", index))
            .on_hover_text(preset.description())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        c.fill(
            x,
            y,
            107.0,
            height,
            6.0,
            Color32::from_white_alpha(if response.hovered() { 32 } else { 18 }),
        );
        c.text(
            x + 53.5,
            y + height / 2.0 - 1.0,
            preset.label(),
            10.0,
            W::Semibold,
            theme::WHITE,
            H::Center,
        );
        c.text(
            x + 53.5,
            y + height / 2.0 + 10.0,
            preset.description(),
            9.0,
            W::Regular,
            theme::GRAY,
            H::Center,
        );
        if response.clicked() && c.live {
            state.apply_preset(preset);
        }
        if state.preset == Some(preset) {
            c.stroke(x, y, 107.0, height, 6.0, 1.0, theme::CYAN);
        }
    }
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
    pub(crate) fn copy_pending(&self) -> bool {
        self.copy_rx.is_some()
    }
    pub(crate) fn latest_output(&self) -> Option<OutputImage> {
        self.latest_result().map(|(_, output)| output)
    }
    fn latest_result(&self) -> Option<(TaskId, OutputImage)> {
        self.rows
            .iter()
            .filter_map(|row| match &row.status {
                TaskStatus::Success(TaskResult::Processed(output)) => {
                    Some((row.id, output.clone()))
                }
                _ => None,
            })
            .chain(self.latest_success.clone())
            .max_by_key(|(id, _)| *id)
    }
    fn select_latest_result(&mut self) -> bool {
        if let Some(result) = self.latest_result() {
            if let Some(row) = self.rows.iter_mut().find(|row| row.id == result.0) {
                row.seen = true;
            }
            self.latest_success = Some(result.clone());
            self.result = Some(result);
            self.result_texture = None;
            self.tab = Tab::Result;
            true
        } else {
            false
        }
    }
    fn apply_preset(&mut self, preset: Preset) {
        let (format, size_index) = match preset {
            Preset::Archive => (OutputFormat::Png, 0),
            Preset::Share => (OutputFormat::Jpeg, 1),
            Preset::Web => (OutputFormat::WebP, 2),
        };
        self.format = format;
        self.quality = 80;
        self.size_index = size_index;
        self.preset = Some(preset);
        self.message = None;
    }
    fn expected_dimensions(&self, source: &LoadedImage) -> (u32, u32) {
        MAX_EDGES[self.size_index].map_or((source.width, source.height), |edge| {
            crate::image_tasks::fit_dimensions(source.width, source.height, edge)
        })
    }
    fn output_summary(&self, source: &LoadedImage) -> String {
        let (width, height) = self.expected_dimensions(source);
        if self.format == OutputFormat::Jpeg {
            format!("JPEG {} · {width} × {height}", self.quality)
        } else {
            format!("{} · {width} × {height}", self.format.label())
        }
    }
    fn current_settings_label(&self) -> String {
        let name = self
            .preset
            .map(Preset::label)
            .unwrap_or(crate::tr!("自定义", "Custom"));
        self.source.as_ref().map_or_else(
            || {
                crate::tr!(
                    "{name} · 导入后显示输出尺寸",
                    "{name} · import to see output dimensions";
                )
            },
            |source| format!("{name} · {}", self.output_summary(source)),
        )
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
        let mut done = 0;
        let mut failed = 0;
        let mut cancelled = 0;
        for row in self.rows.iter().filter(|row| !row.seen) {
            match row.status {
                TaskStatus::Success(_) => done += 1,
                TaskStatus::Failed(_) => failed += 1,
                TaskStatus::Cancelled => cancelled += 1,
                _ => {}
            }
        }
        let mut parts = Vec::new();
        if failed > 0 {
            parts.push(crate::tr!("失败 {failed}", "Failed {failed}";));
        }
        if cancelled > 0 {
            parts.push(crate::tr!("取消 {cancelled}", "Cancelled {cancelled}";));
        }
        if done > 0 {
            parts.push(crate::tr!("结果 {done}", "Done {done}";));
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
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
    pub(crate) fn end_keyboard_session(&mut self) {
        self.keyboard_active = false;
        self.keyboard_focus_requested = false;
    }
    pub(crate) fn handle_detail_escape(&mut self, ctx: &egui::Context) -> bool {
        if self.detail.is_some()
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.detail = None;
            true
        } else {
            false
        }
    }
    pub(crate) fn handle_discard_escape(&mut self, ctx: &egui::Context) -> bool {
        if self.discard.is_some()
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.discard = None;
            true
        } else {
            false
        }
    }
    fn remember_redactions(&mut self) {
        if self.undo.len() == MAX_UNDO {
            self.undo.remove(0);
        }
        self.undo.push(self.redactions.clone());
    }
    fn undo_redactions(&mut self) {
        if let Some(previous) = self.undo.pop() {
            self.redactions = previous;
        } else {
            self.redactions.pop();
        }
    }
    fn close_image(&mut self) {
        if let Some(id) = self.loading.take() {
            self.engine().cancel(id);
        }
        self.loading_path = None;
        self.source = None;
        self.source_texture = None;
        self.redactions.clear();
        self.undo.clear();
        self.reset_view();
    }
    fn load(&mut self, path: PathBuf) -> Result<(), String> {
        if !self.redactions.is_empty() {
            self.discard = Some(DiscardAction::Load(path));
            self.keyboard_focus_requested = true;
            return Ok(());
        }
        self.load_confirmed(path)
    }
    fn load_confirmed(&mut self, path: PathBuf) -> Result<(), String> {
        if let Some(old) = self.loading.take() {
            self.engine().cancel(old);
        }
        let id = self
            .engine()
            .submit_load(path.clone())
            .map_err(|error| load_error(&path, &error))?;
        self.keyboard_focus_requested = true;
        self.loading = Some(id);
        self.loading_path = Some(path);
        self.tab = Tab::Editor;
        self.message = None;
        self.cancel_drag();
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
            max_edge: MAX_EDGES[self.size_index],
        };
        let count = self.redactions.len();
        let summary = format!(
            "{} · {}",
            self.output_summary(&source),
            crate::tr!("打码 {count} 处", "{count} redactions";),
        );
        let id = self.engine().submit_process(request)?;
        self.rows.push(Row {
            id,
            name: filename(&source.source_path),
            summary,
            status: TaskStatus::Queued,
            seen: false,
            cancel_requested: false,
        });
        self.trim_rows();
        self.filter = JobFilter::All;
        self.first = self.rows.len().saturating_sub(1) / 4 * 4;
        self.tab = Tab::Tasks;
        self.message = None;
        Ok(())
    }
    fn trim_rows(&mut self) {
        while self.rows.len() > MAX_ROWS {
            let expired = self.engine.as_ref().and_then(|engine| {
                self.rows
                    .iter()
                    .take(MAX_ROWS)
                    .position(|row| engine.snapshot(row.id).is_none())
            });
            let Some(index) =
                expired.or_else(|| self.rows.iter().position(|row| row.status.is_terminal()))
            else {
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
    }
    fn clear_finished(&mut self) {
        // Keep the latest deliverable reachable after its history row is removed.
        let tab = self.tab;
        self.select_latest_result();
        self.tab = tab;
        if let Some(engine) = &self.engine {
            for row in self.rows.iter().filter(|row| row.status.is_terminal()) {
                engine.forget(row.id);
            }
        }
        self.rows.retain(|row| !row.status.is_terminal());
        self.first = self.first.min(self.rows.len().saturating_sub(1) / 4 * 4);
        self.message = Some(
            crate::tr!(
                "已清理记录，结果文件保留",
                "History cleared; result files kept"
            )
            .into(),
        );
    }
    /// Returns a newly queued retry ID; list and detail share the exact same action.
    fn run_task_action(&mut self, id: TaskId) -> Option<TaskId> {
        let index = self.rows.iter().position(|row| row.id == id)?;
        match self.rows[index].status.clone() {
            TaskStatus::Success(_) => {
                self.select_result(index);
                self.detail = None;
            }
            TaskStatus::Failed(_) | TaskStatus::Cancelled => match self.engine().retry(id) {
                Ok(new) => {
                    self.rows.push(Row {
                        id: new,
                        name: self.rows[index].name.clone(),
                        summary: self.rows[index].summary.clone(),
                        status: TaskStatus::Queued,
                        seen: false,
                        cancel_requested: false,
                    });
                    self.trim_rows();
                    self.message = None;
                    return Some(new);
                }
                Err(error) => self.message = Some(error),
            },
            _ => {
                if self.engine().cancel(id) {
                    self.rows[index].cancel_requested = true;
                }
            }
        }
        None
    }
    fn feedback_footer(&mut self, c: &Card, fallback: &str, copy_path: Option<&Path>) {
        // A new load/submit error must remain visible over older per-output copy feedback.
        let feedback = self
            .message
            .clone()
            .map(|message| (message, None))
            .or_else(|| {
                copy_path.and_then(|path| {
                    self.copy_message(path)
                        .map(|message| (message.to_owned(), Some(path)))
                })
            });
        let Some((message, path)) = feedback else {
            note(c, 336.0, fallback, theme::GRAY);
            return;
        };
        c.text(
            43.0,
            336.0,
            &c.fit(&message, 10.5, W::Regular, 282.0),
            10.5,
            W::Regular,
            theme::GRAY,
            H::Left,
        );
        let detail = c
            .hit(333.0, 325.0, 43.0, 19.0, "image-feedback-detail")
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        c.centered_text(
            354.5,
            334.5,
            crate::tr!("详情", "Details"),
            10.5,
            W::Semibold,
            theme::CYAN,
            H::Center,
        );
        if c.live && detail.clicked() {
            self.detail = Some(Detail::Feedback(path.map_or(message.clone(), |path| {
                format!("{message}\n\n{}", path.display())
            })));
            self.detail_scroll = 0.0;
        }
    }
    fn copy_result(&mut self, path: PathBuf) -> bool {
        if self.copy_pending() {
            return false;
        }
        self.message = None;
        let (tx, rx) = mpsc::channel();
        let name = filename(&path);
        let copied_path = path.clone();
        match std::thread::Builder::new()
            .name("daozai-image-copy".into())
            .spawn(move || {
                let _ = tx.send(crate::image_task_platform::copy_image(&path));
            }) {
            Ok(_) => {
                self.copy_rx = Some(rx);
                self.copy_path = Some(copied_path.clone());
                self.set_copy_feedback(
                    copied_path,
                    crate::tr!("正在复制：{name}", "Copying: {name}";),
                    CopyState::Copying,
                );
                true
            }
            Err(error) => {
                self.set_copy_feedback(
                    copied_path,
                    crate::tr!(
                        "复制失败：{name} · {error}，请重试",
                        "Copy failed: {name} · {error}; try again";
                    ),
                    CopyState::Failed,
                );
                false
            }
        }
    }
    fn set_copy_feedback(&mut self, path: PathBuf, message: String, state: CopyState) {
        self.copy_feedback.retain(|feedback| feedback.path != path);
        self.copy_feedback.push(CopyFeedback {
            path,
            message,
            state,
        });
        if self.copy_feedback.len() > MAX_ROWS {
            self.copy_feedback.remove(0);
        }
    }
    pub(crate) fn copy_message(&self, path: &Path) -> Option<&str> {
        self.copy_feedback
            .iter()
            .find_map(|feedback| (feedback.path == path).then_some(feedback.message.as_str()))
    }
    pub(crate) fn copy_state(&self, path: &Path) -> Option<CopyState> {
        self.copy_feedback
            .iter()
            .find_map(|feedback| (feedback.path == path).then_some(feedback.state))
    }
    fn poll_copy(&mut self) {
        let Some(rx) = &self.copy_rx else {
            return;
        };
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
            self.copy_rx = None;
            if let Some(path) = self.copy_path.take() {
                let name = filename(&path);
                let state = if outcome.is_ok() {
                    CopyState::Copied
                } else {
                    CopyState::Failed
                };
                let message = match outcome {
                    Ok(()) => {
                        crate::tr!("已复制图片和文件：{name}", "Image and file copied: {name}";)
                    }
                    Err(error) => crate::tr!(
                        "复制失败：{name} · {error}，请重试",
                        "Copy failed: {name} · {error}; try again";
                    ),
                };
                self.set_copy_feedback(path, message, state);
            }
        }
    }
}

impl App {
    pub fn show_image_tools(&mut self) {
        self.open_image_tools();
    }

    fn open_image_tools(&mut self) -> bool {
        let from_workbench = self.control_center_open && self.workbench_return;
        let return_view = if self.control_center_open {
            match self.controls.view {
                View::Workbench => View::Workbench,
                View::Images => self.image_tools.return_view,
                _ => View::Home,
            }
        } else {
            View::Home
        };
        if !self.open_control_view(View::Images) { return false; }
        self.workbench_return = from_workbench;
        self.image_tools.return_view = return_view;
        self.image_tools.tab = Tab::Editor;
        self.image_tools.detail = None;
        true
    }
    pub(crate) fn show_image_tasks(&mut self) {
        if self.open_image_tools() { self.image_tools.tab = Tab::Tasks; }
    }
    pub(crate) fn show_latest_image_result(&mut self) -> bool {
        if self.image_tools.latest_output().is_none() {
            return false;
        }
        self.open_image_tools() && self.image_tools.select_latest_result()
    }
    pub(crate) fn copy_latest_image_result(&mut self) -> bool {
        let Some(output) = self.image_tools.latest_output() else {
            return false;
        };
        self.image_tools.copy_result(output.path)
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
        if !self.open_image_tools() { return; }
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
                        state.undo.clear();
                        state.reset_view();
                        state.loading = None;
                        state.loading_path = None;
                        state.engine.as_ref().unwrap().forget(id);
                    }
                    TaskStatus::Failed(error) => {
                        state.message = Some(
                            state
                                .loading_path
                                .take()
                                .map_or(error.clone(), |path| load_error(&path, &error)),
                        );
                        state.loading = None;
                        state.engine.as_ref().unwrap().forget(id);
                    }
                    TaskStatus::Cancelled => {
                        state.loading = None;
                        state.loading_path = None;
                        state.engine.as_ref().unwrap().forget(id);
                    }
                    _ => {}
                }
            } else {
                state.loading = None;
                let error = crate::tr!(
                    "图片读取记录已过期，请重新导入",
                    "Image load expired; import it again"
                );
                state.message = Some(
                    state
                        .loading_path
                        .take()
                        .map_or_else(|| error.to_owned(), |path| load_error(&path, error)),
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
                    if let TaskStatus::Success(TaskResult::Processed(output)) = &row.status {
                        if state
                            .latest_success
                            .as_ref()
                            .is_none_or(|(id, _)| row.id > *id)
                        {
                            state.latest_success = Some((row.id, output.clone()));
                        }
                    }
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
        state.poll_copy();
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
        .on_hover_text(format!(
            "{}\n{label}",
            crate::tr!("查看后台任务与处理结果", "View background jobs and results")
        ))
        .clicked()
        {
            self.show_image_tasks();
        }
    }

    pub(crate) fn draw_image_tools(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        if !c.ui.input(|input| input.focused) {
            self.image_tools.keyboard_active = false;
        }
        let dialog_open =
            self.settings_open || self.task_dialog.is_some() || self.calendar.draft.is_some();
        // Hovering the island must not take focus from the foreground app.
        // An explicit click in the image workspace starts a local key session.
        if c.live
            && !dialog_open
            && (self.image_tools.keyboard_focus_requested
                || c.ui.input(|input| {
                    input.pointer.any_pressed()
                        && input
                            .pointer
                            .interact_pos()
                            .is_some_and(|point| c.rect(43.0, 40.0, 333.0, 304.0).contains(point))
                }))
        {
            self.image_tools.keyboard_active = true;
            self.image_tools.keyboard_focus_requested = false;
            cmds.push(Cmd::Focus);
        }
        self.controls.editing = self.image_tools.keyboard_active
            || self.image_tools.drag_start.is_some()
            || self.image_tools.discard.is_some();
        let text_focused =
            c.ui.ctx()
                .memory(|memory| memory.focused())
                .is_some_and(|id| egui::TextEdit::load_state(c.ui.ctx(), id).is_some());
        let shortcuts_allowed = c.live
            && self.image_tools.keyboard_active
            && self.control_center_open
            && self.controls.view == View::Images
            && c.ui.input(|input| input.focused)
            && !text_focused
            && !c
                .ui
                .ctx()
                .memory(|memory| memory.any_popup_open() || memory.top_modal_layer().is_some())
            && !self.settings_open
            && self.task_dialog.is_none()
            && self.calendar.draft.is_none()
            && self.image_tools.discard.is_none()
            && self.image_tools.detail.is_none()
            && self.image_tools.drag_start.is_none();
        if shortcuts_allowed {
            if self.image_tools.tab == Tab::Editor
                && self.image_tools.loading.is_none()
                && c.ui
                    .input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Z))
            {
                self.image_tools.undo_redactions();
            }
            if matches!(self.image_tools.tab, Tab::Editor | Tab::Export)
                && self.image_tools.source.is_some()
                && self.image_tools.loading.is_none()
                && c.ui
                    .input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Enter))
            {
                if let Err(error) = self.image_tools.submit() {
                    self.image_tools.message = Some(error);
                }
            }
        }
        if self.image_tools.discard.is_some() {
            self.draw_image_discard_confirmation(c);
            return;
        }
        let task_count = self.image_tools.rows.len();
        let task_label = if task_count == 0 {
            crate::tr!("任务", "Jobs").to_owned()
        } else {
            crate::tr!("任务 {task_count}", "Jobs {task_count}";)
        };
        let result_label = if self.image_tools.rows.iter().any(|row| {
            !row.seen && matches!(row.status, TaskStatus::Success(TaskResult::Processed(_)))
        }) {
            crate::tr!("结果·新", "Result · new")
        } else {
            crate::tr!("结果", "Result")
        };
        for (x, width, tab, label, id) in [
            (
                43.0,
                72.0,
                Tab::Editor,
                crate::tr!("编辑", "Edit"),
                "image-tab-editor",
            ),
            (
                123.0,
                86.0,
                Tab::Export,
                crate::tr!("导出设置", "Export"),
                "image-tab-export",
            ),
            (
                217.0,
                72.0,
                Tab::Tasks,
                task_label.as_str(),
                "image-tab-tasks",
            ),
            (297.0, 79.0, Tab::Result, result_label, "image-tab-result"),
        ] {
            if button(
                c,
                x,
                40.0,
                width,
                &c.fit(label, 11.0, W::Semibold, width - 12.0),
                id,
                true,
            ) {
                self.image_tools.cancel_drag();
                if tab == Tab::Result && self.image_tools.result.is_none() {
                    self.image_tools.select_latest_result();
                }
                self.image_tools.tab = tab;
                self.image_tools.detail = None;
            }
            if self.image_tools.tab == tab {
                c.stroke(x, 40.0, width, 25.0, 7.0, 1.0, theme::CYAN);
            }
        }
        if button(
            c,
            315.0,
            6.0,
            61.0,
            crate::tr!("导入图片", "Import"),
            "image-import",
            true,
        ) {
            cmds.push(Cmd::ChooseImage);
        }
        if self.image_tools.detail.is_some() {
            self.draw_image_detail(c);
            return;
        }
        match self.image_tools.tab {
            Tab::Editor => self.draw_image_editor(c, cmds),
            Tab::Export => self.draw_image_export(c),
            Tab::Tasks => self.draw_image_jobs(c, cmds),
            Tab::Result => self.draw_image_result(c, cmds),
        }
    }

    fn draw_image_detail(&mut self, c: &Card) {
        let state = &mut self.image_tools;
        let Some(detail) = state.detail.clone() else {
            return;
        };
        let (text, task_action) = match detail {
            Detail::Task(id) => match state.rows.iter().find(|row| row.id == id) {
                Some(row) => {
                    let (status, _, action) = job_presentation(row);
                    let status = if matches!(row.status, TaskStatus::Failed(_)) {
                        format!("{}：{status}", crate::tr!("失败", "Failed"))
                    } else {
                        status
                    };
                    (
                        format!(
                            "#{} {}\n\n{}\n{}\n\n{}\n{}",
                            row.id,
                            row.name,
                            crate::tr!("提交时的设置", "Submitted settings"),
                            row.summary,
                            crate::tr!("状态", "Status"),
                            status
                        ),
                        Some((
                            id,
                            action,
                            row.status.is_terminal() || !row.cancel_requested,
                        )),
                    )
                }
                None => (
                    crate::tr!(
                        "任务记录已清理，结果文件保留",
                        "Task history was cleared; result files kept"
                    )
                    .to_owned(),
                    None,
                ),
            },
            Detail::Feedback(text) => (text, None),
        };
        c.text(
            43.0,
            76.0,
            crate::tr!("完整详情", "Full details"),
            11.0,
            W::Semibold,
            theme::WHITE,
            H::Left,
        );
        detail_text(c, &text, &mut state.detail_scroll, state.keyboard_active);
        let escape = c.live && state.handle_detail_escape(c.ui.ctx());
        if button(
            c,
            43.0,
            300.0,
            162.0,
            crate::tr!("返回", "Back"),
            "image-detail-back",
            true,
        ) || escape
        {
            state.detail = None;
        }
        if let Some((id, label, enabled)) = task_action {
            if button(
                c,
                214.0,
                300.0,
                162.0,
                label,
                ("image-detail-action", id),
                enabled,
            ) {
                if let Some(new) = state.run_task_action(id) {
                    state.detail = Some(Detail::Task(new));
                    state.detail_scroll = 0.0;
                }
            }
            state.feedback_footer(
                c,
                crate::tr!("滚动查看完整内容", "Scroll to read all details"),
                None,
            );
        } else {
            note(
                c,
                336.0,
                crate::tr!("滚动查看完整内容", "Scroll to read all details"),
                theme::GRAY,
            );
        }
    }

    fn draw_image_discard_confirmation(&mut self, c: &Card) {
        let replacing = matches!(self.image_tools.discard, Some(DiscardAction::Load(_)));
        c.text(
            43.0,
            101.0,
            crate::tr!("保留当前打码？", "Keep current redactions?"),
            14.0,
            W::Semibold,
            theme::WHITE,
            H::Left,
        );
        note(
            c,
            132.0,
            crate::tr!(
                "继续将丢弃当前图片上的打码。",
                "Continuing discards this image's redactions."
            ),
            theme::GRAY,
        );
        note(
            c,
            151.0,
            crate::tr!(
                "已提交的任务和原文件不受影响。",
                "Submitted jobs and the original file are kept."
            ),
            theme::GRAY,
        );
        let cancel = button(
            c,
            43.0,
            179.0,
            162.0,
            crate::tr!("继续编辑", "Keep editing"),
            "image-discard-cancel",
            true,
        );
        let confirm_label = if replacing {
            crate::tr!("丢弃并导入", "Discard and import")
        } else {
            crate::tr!("丢弃并关闭", "Discard and close")
        };
        let confirm = button(
            c,
            214.0,
            179.0,
            162.0,
            &c.fit(confirm_label, 11.0, W::Semibold, 150.0),
            "image-discard-confirm",
            true,
        );
        let escape = c.live && self.image_tools.handle_discard_escape(c.ui.ctx());
        if cancel || escape {
            self.image_tools.discard = None;
        } else if confirm {
            match self.image_tools.discard.take() {
                Some(DiscardAction::Close) => self.image_tools.close_image(),
                Some(DiscardAction::Load(path)) => {
                    if let Err(error) = self.image_tools.load_confirmed(path) {
                        self.image_tools.message = Some(error);
                    }
                }
                None => {}
            }
        }
    }

    fn draw_image_editor(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        let state = &mut self.image_tools;
        let source = state.source.clone();
        let canvas_rect = source_canvas();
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
        let canvas = c.clipped(
            canvas_rect.left(),
            canvas_rect.top(),
            canvas_rect.width(),
            canvas_rect.height(),
        );
        canvas.fill(
            canvas_rect.left(),
            canvas_rect.top(),
            canvas_rect.width(),
            canvas_rect.height(),
            6.0,
            Color32::from_gray(38),
        );
        if let (Some(source), Some(texture)) = (&source, &state.source_texture) {
            // Image textures bypass skin recolouring; the redaction preview must
            // retain the exact opaque black used by the output encoder.
            let ink = state
                .mask_texture
                .get_or_insert_with(|| {
                    let texture = c.ui.ctx().load_texture(
                        "image-redaction-ink",
                        egui::ColorImage::new([1, 1], Color32::BLACK),
                        egui::TextureOptions::NEAREST,
                    );
                    crate::skin_paint::mark_colored(texture.id());
                    texture
                })
                .id();
            crate::skin_paint::mark_colored(texture.id());
            crate::skin_paint::mark_colored(ink);
            let hit = canvas
                .hit_drag(
                    canvas_rect.left(),
                    canvas_rect.top(),
                    canvas_rect.width(),
                    canvas_rect.height(),
                    "image-redaction-canvas",
                )
                .on_hover_text(crate::tr!(
                    "拖框打码 · 滚轮放大 · 右键平移 · Ctrl+Z 撤销",
                    "Drag to redact · wheel to zoom · right-drag to pan · Ctrl+Z to undo"
                ));
            if hit.hovered() && c.live {
                let delta = c.ui.input(|i| i.raw_scroll_delta.y);
                if delta != 0.0 {
                    state.zoom = (state.zoom * (delta * 0.004).exp()).clamp(1.0, 12.0);
                }
                if c.ui.input(|i| i.pointer.secondary_down()) {
                    state.pan += c.ui.input(|i| i.pointer.delta()) / c.s;
                }
            }
            let scale = (canvas_rect.width() / source.width as f32)
                .min(canvas_rect.height() / source.height as f32)
                * state.zoom;
            let size = Vec2::new(source.width as f32, source.height as f32) * scale;
            state.pan.x = state.pan.x.clamp(
                -(size.x - canvas_rect.width()).max(0.0) / 2.0,
                (size.x - canvas_rect.width()).max(0.0) / 2.0,
            );
            state.pan.y = state.pan.y.clamp(
                -(size.y - canvas_rect.height()).max(0.0) / 2.0,
                (size.y - canvas_rect.height()).max(0.0) / 2.0,
            );
            let origin = canvas_rect.center() + state.pan - size / 2.0;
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
                                state.remember_redactions();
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
            let import = canvas
                .hit(43.0, 80.0, 333.0, 160.0, "image-empty-import")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if c.live && state.loading.is_none() && import.clicked() {
                cmds.push(Cmd::ChooseImage);
            }
            canvas.text(
                209.5,
                canvas_rect.center().y - 8.0,
                crate::tr!(
                    "拖入图片，或点击这里选择文件",
                    "Drop an image, or click to choose a file"
                ),
                11.0,
                W::Semibold,
                theme::GRAY,
                H::Center,
            );
            canvas.text(
                209.5,
                canvas_rect.center().y + 14.0,
                crate::tr!(
                    "PNG / JPEG / WebP · 保留原文件",
                    "PNG / JPEG / WebP · original kept"
                ),
                10.0,
                W::Regular,
                theme::GRAY,
                H::Center,
            );
        }
        if state.loading.is_some() {
            canvas.text(
                209.5,
                canvas_rect.bottom() - 12.0,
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
                243.0,
                width,
                label,
                id,
                match id {
                    "image-undo" => {
                        source.is_some()
                            && state.loading.is_none()
                            && (!state.redactions.is_empty() || !state.undo.is_empty())
                    }
                    "image-clear" => {
                        source.is_some() && state.loading.is_none() && !state.redactions.is_empty()
                    }
                    "image-fit" => source.is_some(),
                    _ => source.is_some() || state.loading.is_some(),
                },
            ) {
                match id {
                    "image-undo" => state.undo_redactions(),
                    "image-clear" => {
                        state.remember_redactions();
                        state.redactions.clear();
                    }
                    "image-fit" => state.reset_view(),
                    _ => {
                        if state.redactions.is_empty() {
                            state.close_image();
                        } else {
                            state.discard = Some(DiscardAction::Close);
                            state.keyboard_focus_requested = true;
                        }
                    }
                }
            }
        }
        preset_buttons(c, state, 271.0, 25.0);
        if primary_button(
            c,
            300.0,
            crate::tr!("开始处理 · Ctrl+Enter", "Process · Ctrl+Enter"),
            "image-process",
            source.is_some() && state.loading.is_none(),
        ) {
            if let Err(error) = state.submit() {
                state.message = Some(error);
            }
        }
        let fallback = if source.is_some() && state.loading.is_none() && state.redactions.is_empty()
        {
            crate::tr!(
                "拖动框选打码，也可直接处理",
                "Drag to redact, or process directly"
            )
            .to_owned()
        } else {
            state.current_settings_label()
        };
        state.feedback_footer(c, &fallback, None);
    }

    fn draw_image_export(&mut self, c: &Card) {
        let state = &mut self.image_tools;
        note(c, 78.0, &state.current_settings_label(), theme::GRAY);
        preset_buttons(c, state, 87.0, 35.0);
        c.text(
            43.0,
            143.0,
            crate::tr!("输出格式", "Output format"),
            11.0,
            W::Semibold,
            theme::GRAY,
            H::Left,
        );
        for (i, format) in [OutputFormat::Png, OutputFormat::Jpeg, OutputFormat::WebP]
            .into_iter()
            .enumerate()
        {
            let x = 43.0 + i as f32 * 113.0;
            if button(
                c,
                x,
                151.0,
                107.0,
                format.label(),
                ("image-format", i),
                true,
            ) {
                state.format = format;
                state.preset = None;
                state.message = None;
            }
            if state.format == format {
                c.stroke(x, 151.0, 107.0, 25.0, 7.0, 1.0, theme::CYAN);
            }
        }
        if state.format == OutputFormat::Jpeg {
            c.text(
                43.0,
                200.0,
                &format!("{} {}", crate::tr!("质量", "Quality"), state.quality),
                11.0,
                W::Regular,
                theme::GRAY,
                H::Left,
            );
            let r = c.hit_drag(132.0, 183.0, 244.0, 25.0, "image-quality");
            if c.live && (r.clicked() || r.dragged()) {
                if let Some(point) = r.interact_pointer_pos() {
                    state.quality = (((c.to_local(point).x - 132.0) / 244.0 * 99.0).round() as i32
                        + 1)
                    .clamp(1, 100) as u8;
                    state.preset = None;
                    state.message = None;
                }
            }
            c.fill(132.0, 194.0, 244.0, 3.0, 1.0, theme::DIM);
            c.circle(
                132.0 + (state.quality - 1) as f32 / 99.0 * 244.0,
                195.5,
                4.0,
                theme::CYAN,
            );
        } else {
            c.text(
                43.0,
                200.0,
                crate::tr!("无损编码", "Lossless encoding"),
                11.0,
                W::Regular,
                theme::GRAY,
                H::Left,
            );
        }
        c.text(
            43.0,
            228.0,
            crate::tr!("最长边 · 仅缩小", "Max edge · only downscale"),
            11.0,
            W::Semibold,
            theme::GRAY,
            H::Left,
        );
        for (index, label) in [crate::tr!("原尺寸", "Original"), "1920", "1280", "640"]
            .into_iter()
            .enumerate()
        {
            let x = 43.0 + index as f32 * 85.0;
            if button(c, x, 236.0, 78.0, label, ("image-max-edge", index), true) {
                state.size_index = index;
                state.preset = None;
                state.message = None;
            }
            if state.size_index == index {
                c.stroke(x, 236.0, 78.0, 25.0, 7.0, 1.0, theme::CYAN);
            }
        }
        let dimensions = state.source.as_ref().map_or_else(
            || {
                crate::tr!(
                    "导入图片后显示准确输出尺寸",
                    "Import an image to see output dimensions"
                )
                .to_owned()
            },
            |source| {
                format!(
                    "{}：{}",
                    crate::tr!("预计输出", "Output dimensions"),
                    state.output_summary(source)
                )
            },
        );
        note(c, 285.0, &dimensions, theme::CYAN);
        if primary_button(
            c,
            300.0,
            crate::tr!("开始处理 · Ctrl+Enter", "Process · Ctrl+Enter"),
            "image-process",
            state.source.is_some() && state.loading.is_none(),
        ) {
            if let Err(error) = state.submit() {
                state.message = Some(error);
            }
        }
        state.feedback_footer(
            c,
            crate::tr!(
                "原文件保留 · 完成后显示实际文件大小",
                "Original kept · actual file size shown after processing"
            ),
            None,
        );
    }

    fn draw_image_jobs(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        let state = &mut self.image_tools;
        for (index, filter) in JobFilter::ALL.into_iter().enumerate() {
            let count = state
                .rows
                .iter()
                .filter(|row| filter.accepts(&row.status))
                .count();
            let x = 43.0 + index as f32 * 85.0;
            if button(
                c,
                x,
                73.0,
                78.0,
                &format!("{} {count}", filter.label()),
                ("image-jobs-filter", index),
                true,
            ) {
                state.filter = filter;
                state.first = 0;
                state.message = None;
            }
            if state.filter == filter {
                c.stroke(x, 73.0, 78.0, 25.0, 7.0, 1.0, theme::CYAN);
            }
        }
        let visible: Vec<usize> = state
            .rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| state.filter.accepts(&row.status).then_some(index))
            .collect();
        let last_page = visible.len().saturating_sub(1) / 4 * 4;
        state.first = state.first.min(last_page);
        let mut action = None;
        let mut open_detail = None;
        for (offset, &index) in visible.iter().skip(state.first).take(4).enumerate() {
            let y = 104.0 + offset as f32 * 46.0;
            if c.live
                && c.painter
                    .clip_rect()
                    .contains_rect(c.rect(43.0, y, 333.0, 43.0))
            {
                state.rows[index].seen = true;
            }
            let row = &state.rows[index];
            c.fill(43.0, y, 333.0, 43.0, 6.0, Color32::from_white_alpha(12));
            c.text(
                51.0,
                y + 13.0,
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
            c.text(
                51.0,
                y + 26.0,
                &c.fit(&row.summary, 9.0, W::Regular, 245.0),
                9.0,
                W::Regular,
                theme::GRAY,
                H::Left,
            );
            let (label, color, button_label) = job_presentation(row);
            c.text(
                51.0,
                y + 38.0,
                &c.fit(&label, 9.5, W::Regular, 245.0),
                9.5,
                W::Regular,
                color,
                H::Left,
            );
            if c.hit(49.0, y + 15.0, 245.0, 27.0, ("image-job-detail", row.id))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(crate::tr!("点击查看完整详情", "Open full details"))
                .clicked()
                && c.live
            {
                open_detail = Some(row.id);
            }
            if button(
                c,
                304.0,
                y + 10.0,
                64.0,
                button_label,
                ("image-job-action", row.id),
                row.status.is_terminal() || !row.cancel_requested,
            ) {
                action = Some(row.id);
            }
        }
        if visible.is_empty() {
            note(
                c,
                145.0,
                if state.rows.is_empty() {
                    crate::tr!(
                        "编辑图片后点击“开始处理”创建任务",
                        "Edit an image, then choose Process to create a job"
                    )
                } else {
                    crate::tr!("当前分类没有任务", "No jobs in this category")
                },
                theme::GRAY,
            );
            if button(
                c,
                43.0,
                178.0,
                162.0,
                crate::tr!("返回编辑", "Back to editor"),
                "image-jobs-editor",
                true,
            ) {
                state.tab = Tab::Editor;
            }
            if button(
                c,
                214.0,
                178.0,
                162.0,
                crate::tr!("导入图片", "Import image"),
                "image-jobs-import",
                true,
            ) {
                cmds.push(Cmd::ChooseImage);
            }
        }
        if let Some(id) = open_detail {
            state.detail = Some(Detail::Task(id));
            state.detail_scroll = 0.0;
        }
        if let Some(id) = action {
            if state.run_task_action(id).is_some() {
                state.filter = JobFilter::All;
                state.first = state.rows.len().saturating_sub(1) / 4 * 4;
            }
        }
        if button(
            c,
            43.0,
            300.0,
            61.0,
            crate::tr!("上一页", "Previous"),
            "image-jobs-prev",
            state.first > 0,
        ) {
            state.first = state.first.saturating_sub(4);
        }
        if button(
            c,
            112.0,
            300.0,
            61.0,
            crate::tr!("下一页", "Next"),
            "image-jobs-next",
            state.first + 4 < visible.len(),
        ) {
            state.first += 4;
        }
        if button(
            c,
            264.0,
            300.0,
            112.0,
            crate::tr!("清理已结束", "Clear finished"),
            "image-jobs-clear",
            state.rows.iter().any(|row| row.status.is_terminal()),
        ) {
            state.clear_finished();
        }
        let from = if visible.is_empty() {
            0
        } else {
            state.first + 1
        };
        let to = (state.first + 4).min(visible.len());
        c.text(
            218.5,
            317.0,
            &format!("{from}–{to} / {}", visible.len()),
            9.5,
            W::Regular,
            theme::GRAY,
            H::Center,
        );
        state.feedback_footer(
            c,
            crate::tr!(
                "后台串行处理，收起或切页后继续",
                "Runs in background when collapsed or on another page"
            ),
            None,
        );
    }

    fn draw_image_result(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        let state = &mut self.image_tools;
        if button(
            c,
            284.0,
            71.0,
            92.0,
            crate::tr!("最新结果", "Latest result"),
            "image-result-latest",
            state.latest_output().is_some(),
        ) {
            state.select_latest_result();
        }
        let Some((id, output)) = state.result.clone() else {
            note(
                c,
                146.0,
                crate::tr!(
                    "处理完成后，在这里预览和取用结果",
                    "Finished images will be available here"
                ),
                theme::GRAY,
            );
            if button(
                c,
                43.0,
                178.0,
                162.0,
                crate::tr!("返回编辑", "Back to editor"),
                "image-result-editor",
                true,
            ) {
                state.tab = Tab::Editor;
            }
            if button(
                c,
                214.0,
                178.0,
                162.0,
                crate::tr!("导入图片", "Import image"),
                "image-result-import",
                true,
            ) {
                cmds.push(Cmd::ChooseImage);
            }
            state.feedback_footer(
                c,
                crate::tr!(
                    "先导入图片，选择预设后开始处理",
                    "Import an image, choose a preset, then process"
                ),
                None,
            );
            return;
        };
        if state.result_texture.is_none() {
            state.result_texture =
                Some(texture(c.ui.ctx(), "image-output-preview", &output.preview));
        }
        let metadata = format!(
            "#{} · {} · {} × {} · {}",
            id,
            output.format.label(),
            output.width,
            output.height,
            bytes(output.size)
        );
        c.text(
            43.0,
            88.0,
            &c.fit(&metadata, 10.0, W::Regular, 233.0),
            10.0,
            W::Regular,
            theme::GRAY,
            H::Left,
        );
        c.hit(43.0, 72.0, 233.0, 25.0, "image-result-metadata")
            .on_hover_text(metadata);
        let width = output.preview.width() as f32;
        let height = output.preview.height() as f32;
        let scale = (333.0 / width).min(120.0 / height);
        let size = Vec2::new(width, height) * scale;
        let pos = Pos2::new(209.5, 159.0) - size / 2.0;
        c.painter.image(
            state.result_texture.as_ref().unwrap().id(),
            c.rect(pos.x, pos.y, size.x, size.y),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        note(c, 232.0, &filename(&output.path), theme::GRAY);
        if primary_button(
            c,
            239.0,
            crate::tr!("复制图片", "Copy image"),
            "image-result-copy",
            state.copy_rx.is_none(),
        ) {
            state.copy_result(output.path.clone());
        }
        if button(
            c,
            43.0,
            270.0,
            105.0,
            crate::tr!("打开结果", "Open result"),
            "image-result-open",
            true,
        ) {
            cmds.push(Cmd::Open(output.path.clone()));
        }
        if button(
            c,
            156.0,
            270.0,
            105.0,
            crate::tr!("定位文件", "Show in folder"),
            "image-result-reveal",
            true,
        ) {
            cmds.push(Cmd::Reveal(output.path.clone()));
        }
        if button(
            c,
            269.0,
            270.0,
            107.0,
            crate::tr!("继续编辑结果", "Edit result"),
            "image-result-edit",
            true,
        ) {
            if let Err(error) = state.load(output.path.clone()) {
                state.message = Some(error);
            }
        }
        let drag = c
            .hit_drag(43.0, 300.0, 333.0, 25.0, "image-result-drag")
            .on_hover_text(crate::tr!(
                "按住并拖到文件夹或接收文件的应用",
                "Drag into a folder or an app that accepts files"
            ))
            .on_hover_cursor(egui::CursorIcon::Grab);
        c.fill(
            43.0,
            300.0,
            333.0,
            25.0,
            7.0,
            Color32::from_white_alpha(if drag.hovered() { 32 } else { 18 }),
        );
        c.text(
            209.5,
            317.0,
            crate::tr!("拖出结果", "Drag result out"),
            11.0,
            W::Semibold,
            theme::WHITE,
            H::Center,
        );
        if c.live && drag.drag_started() {
            cmds.push(Cmd::DragFile(output.path.clone()));
        }
        state.feedback_footer(
            c,
            crate::tr!(
                "这是实际编码结果预览，原文件保留",
                "Preview of the encoded result; original file kept"
            ),
            Some(&output.path),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_tools_undo_shortcut_waits_for_the_pending_image_load() {
        let _guard = crate::ui_tests::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        std::env::set_var(
            "DAOZAI_DATA_DIR",
            std::env::temp_dir().join(format!("daozai-pending-undo-{}", std::process::id())),
        );
        let ctx = egui::Context::default();
        let mut app = App::new(
            &ctx,
            crate::app::Options {
                fetch_lyrics: false,
                pet_idle: 1e9,
            },
        );
        app.control_center_open = true;
        app.controls.show(View::Images);
        let masks = vec![Redaction {
            x: 1,
            y: 1,
            width: 8,
            height: 8,
        }];
        app.image_tools.undo.push(masks.clone());
        app.image_tools.keyboard_active = true;
        app.image_tools.loading = Some(99);
        // Draw a pending state directly so the worker cannot finish between
        // injecting Ctrl+Z and checking whether the editor accepts it.
        let frame = |app: &mut App| {
            let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(420.0, HEIGHT));
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    focused: true,
                    events: vec![egui::Event::Key {
                        key: egui::Key::Z,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::CTRL,
                    }],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.draw_image_tools(&Card::new(ui, Pos2::ZERO, bounds), &mut Vec::new());
                    });
                },
            );
        };
        frame(&mut app);
        assert!(app.image_tools.redactions.is_empty());
        assert_eq!(app.image_tools.undo, vec![masks.clone()]);
        app.image_tools.loading = None;
        frame(&mut app);
        assert_eq!(app.image_tools.redactions, masks);
        assert!(app.image_tools.undo.is_empty());
    }

    #[test]
    fn image_tools_copy_outcomes_survive_real_tab_actions_and_stay_with_the_output_path() {
        let _guard = crate::ui_tests::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let directory = std::env::temp_dir().join(format!(
            "daozai-copy-feedback-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::env::set_var("DAOZAI_DATA_DIR", &directory);
        let ctx = egui::Context::default();
        let mut app = App::new(
            &ctx,
            crate::app::Options {
                fetch_lyrics: false,
                pet_idle: 1e9,
            },
        );
        app.settings.pet = false;
        app.control_center_open = true;
        app.controls.show(View::Images);
        for (id, folder) in [(1, "first"), (2, "second")] {
            let path = directory.join(folder).join("same.png");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let pixels = image::RgbaImage::from_pixel(2, 2, image::Rgba([10, 20, 30, 255]));
            pixels.save(&path).unwrap();
            app.image_tools.rows.push(Row {
                id,
                name: "same.png".into(),
                summary: "PNG".into(),
                status: TaskStatus::Success(TaskResult::Processed(OutputImage {
                    path,
                    width: 2,
                    height: 2,
                    format: OutputFormat::Png,
                    size: 16,
                    preview: Arc::new(pixels),
                })),
                seen: true,
                cancel_requested: false,
            });
        }
        let frame = |app: &mut App, events: Vec<egui::Event>| {
            let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(420.0, HEIGHT));
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    app.poll_image_tasks(ctx);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let card = Card::new(ui, Pos2::ZERO, bounds);
                        app.draw_image_tools(&card, &mut Vec::new());
                    });
                },
            )
        };
        let click = |app: &mut App, id: &str| {
            let point = ctx
                .read_response(egui::Id::new(("card", true, id)))
                .unwrap()
                .rect
                .center();
            frame(app, vec![egui::Event::PointerMoved(point)]);
            for pressed in [true, false] {
                frame(
                    app,
                    vec![egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    }],
                );
            }
        };
        // Match the fixture's native separators: Path equality accepts mixed Windows
        // separators, while the full-details text must contain the exact output path.
        let first = directory.join("first").join("same.png");
        let second = directory.join("second").join("same.png");
        for outcome in [Ok(()), Err("injected clipboard failure".to_owned())] {
            app.image_tools.select_result(0);
            frame(&mut app, vec![]);
            click(&mut app, "image-result-copy");
            assert_eq!(app.image_tools.copy_path.as_deref(), Some(first.as_path()));
            assert_eq!(app.image_tools.copy_state(&first), Some(CopyState::Copying));
            assert!(app.image_tools.copy_pending());
            assert!(
                !app.copy_latest_image_result(),
                "one copy worker must not be replaced by another output"
            );
            // Keep production's asynchronous channel path; only replace its native result.
            let (tx, rx) = mpsc::channel();
            app.image_tools.copy_rx = Some(rx);
            click(&mut app, "image-tab-tasks");
            tx.send(outcome.clone()).unwrap();
            frame(&mut app, vec![]);
            click(&mut app, "image-tab-result");
            click(&mut app, "image-tab-result");
            let expected = app.image_tools.copy_message(&first).unwrap().to_owned();
            assert_eq!(
                app.image_tools.copy_state(&first),
                Some(if outcome.is_ok() {
                    CopyState::Copied
                } else {
                    CopyState::Failed
                })
            );
            assert!(!app.image_tools.copy_pending());
            assert_eq!(
                expected.contains("injected clipboard failure"),
                outcome.is_err()
            );
            assert_eq!(
                expected.starts_with(crate::tr!("已复制图片和文件", "Image and file copied")),
                outcome.is_ok()
            );
            let shown = frame(&mut app, vec![]);
            let prefix = if outcome.is_ok() {
                crate::tr!("已复制图片和文件", "Image and file copied")
            } else {
                crate::tr!("复制失败", "Copy failed")
            };
            assert!(shown.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text().starts_with(prefix) && text.galley.text().contains("same.png"))));
            click(&mut app, "image-feedback-detail");
            let shown = frame(&mut app, vec![]);
            assert!(shown.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text().contains(first.to_str().unwrap())
                    && text.galley.text().contains(&expected))));
            click(&mut app, "image-detail-back");
            frame(&mut app, vec![]);
            click(&mut app, "image-tab-tasks");
            let point = ctx
                .read_response(egui::Id::new(("card", true, ("image-job-action", 2u64))))
                .unwrap()
                .rect
                .center();
            for pressed in [true, false] {
                frame(
                    &mut app,
                    vec![egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    }],
                );
            }
            let shown = frame(&mut app, vec![]);
            assert_eq!(app.image_tools.result.as_ref().unwrap().1.path, second);
            assert!(app.image_tools.copy_message(&second).is_none());
            assert!(!shown.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text().starts_with(crate::tr!("已复制", "Image and file copied"))
                    || text.galley.text().contains("injected clipboard failure"))));
        }
        app.image_tools.select_result(0);
        app.image_tools.tab = Tab::Tasks;
        app.image_tools.message = Some("an older general error".into());
        assert!(app.copy_latest_image_result());
        assert_eq!(app.image_tools.copy_path.as_deref(), Some(second.as_path()));
        assert!(app.image_tools.tab == Tab::Tasks);
        assert_eq!(app.image_tools.result.as_ref().unwrap().1.path, first);
        assert!(app.image_tools.message.is_none());
        assert_eq!(
            app.image_tools.copy_state(&second),
            Some(CopyState::Copying)
        );
    }

    #[test]
    fn image_tools_terminal_badges_distinguish_failed_cancelled_and_successful_jobs() {
        let _guard = crate::ui_tests::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut state = State::default();
        state.rows.push(Row {
            id: 1,
            name: "failed".into(),
            summary: String::new(),
            status: TaskStatus::Failed("error".into()),
            seen: false,
            cancel_requested: false,
        });
        assert!(state
            .badge()
            .unwrap()
            .starts_with(crate::tr!("失败", "Failed")));
        state.rows[0].status = TaskStatus::Cancelled;
        assert!(state
            .badge()
            .unwrap()
            .starts_with(crate::tr!("取消", "Cancelled")));
        state.rows.push(Row {
            id: 2,
            name: "failed".into(),
            summary: String::new(),
            status: TaskStatus::Failed("error".into()),
            seen: false,
            cancel_requested: false,
        });
        let mixed = state.badge().unwrap();
        assert!(mixed.starts_with(crate::tr!("失败", "Failed")));
        assert!(mixed.contains(crate::tr!("取消", "Cancelled")));
        state.rows.push(Row {
            id: 3,
            name: "done".into(),
            summary: String::new(),
            status: TaskStatus::Success(TaskResult::Processed(OutputImage {
                path: PathBuf::from("done.png"),
                width: 1,
                height: 1,
                format: OutputFormat::Png,
                size: 4,
                preview: Arc::new(image::RgbaImage::new(1, 1)),
            })),
            seen: false,
            cancel_requested: false,
        });
        assert!(state.badge().unwrap().contains(crate::tr!("结果", "Done")));
        for row in &mut state.rows {
            row.seen = true;
        }
        assert!(state.badge().is_none());
    }

    #[test]
    fn image_tools_latest_success_survives_history_eviction_and_old_selection() {
        let output = |name: &str| OutputImage {
            path: PathBuf::from(name),
            width: 1,
            height: 1,
            format: OutputFormat::Png,
            size: 4,
            preview: Arc::new(image::RgbaImage::new(1, 1)),
        };
        let latest = output("latest.png");
        let mut state = State {
            latest_success: Some((2, latest.clone())),
            result: Some((1, output("older.png"))),
            ..Default::default()
        };
        state.rows.push(Row {
            id: 2,
            name: "latest".into(),
            summary: String::new(),
            status: TaskStatus::Success(TaskResult::Processed(latest.clone())),
            seen: false,
            cancel_requested: false,
        });
        for id in 3..=26 {
            state.rows.push(Row {
                id,
                name: "cancelled".into(),
                summary: String::new(),
                status: TaskStatus::Cancelled,
                seen: false,
                cancel_requested: false,
            });
        }
        state.trim_rows();
        assert_eq!(state.rows.len(), MAX_ROWS);
        assert!(state.rows.iter().all(|row| row.id != 2));
        assert_eq!(state.latest_output().unwrap().path, latest.path);
        assert!(state.select_latest_result());
        assert_eq!(state.result.as_ref().unwrap().0, 2);
        state.clear_finished();
        assert!(state.rows.is_empty());
        assert_eq!(state.latest_output().unwrap().path, latest.path);
    }
}
