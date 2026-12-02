//! Native task/plan/results UI. Only the explicit Start button approves execution.
use crate::{
    ai_assistant::{
        self, AssistantConfig, DisplayTarget, ImagePreset, Phase, PlanRevision, PlanningContext,
        ProviderKind, Runner, StepStatus, ToolAction,
    },
    ai_assistant_desktop::{self, ScreenSnapshot},
    ai_assistant_platform::{self, ExecutionContext, Executor, LocalStatus},
    ai_assistant_provider::{self, PlanningJob},
    app::{App, Cmd},
    control_center::button,
    image_tasks::{LoadedImage, Redaction},
    paint::{Card, H},
    theme::{self, W},
};
use eframe::egui::{self, Color32, Id, RichText, ScrollArea, Ui, UiBuilder};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

pub(crate) const HEIGHT: f32 = 360.0;
const PRIVACY: &str = "任务文字、工具信息和明确选定的窗口截图发送给模型";
const BILLING: &str = "图片本机处理，按服务商账户计费";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Task,
    Connection,
    Screen,
    Results,
}

struct CaptureJob {
    due: Instant,
    hidden_at: Option<Instant>,
    cancel: Arc<AtomicBool>,
    receiver: Option<mpsc::Receiver<Result<ScreenSnapshot, String>>>,
}

impl Drop for CaptureJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

struct ContextJob {
    revision: PlanRevision,
    receiver: mpsc::Receiver<Result<LocalStatus, String>>,
}

pub(crate) struct State {
    config: AssistantConfig,
    draft: AssistantConfig,
    configured: bool,
    key_draft: String,
    task: String,
    runner: Runner,
    preparation: Option<ContextJob>,
    planning: Option<PlanningJob>,
    planning_context: Option<PlanningContext>,
    executor: Option<Executor>,
    capture: Option<CaptureJob>,
    screen: Option<Arc<ScreenSnapshot>>,
    screen_texture: Option<egui::TextureHandle>,
    input_ready_at: Option<Instant>,
    selected_image: Option<Arc<LoadedImage>>,
    selected_redactions: Vec<Redaction>,
    output: Option<PathBuf>,
    output_size: Option<u64>,
    tab: Tab,
    message: String,
    unseen: bool,
    focused: Option<Id>,
    presented_revision: Option<PlanRevision>,
}

impl Default for State {
    fn default() -> Self {
        let configured = crate::model::config_dir()
            .join("ai-assistant.json")
            .is_file();
        Self::new(AssistantConfig::load(), configured)
    }
}

impl State {
    fn new(config: AssistantConfig, configured: bool) -> Self {
        Self {
            draft: config.clone(),
            config,
            configured,
            key_draft: String::new(),
            task: String::new(),
            runner: Runner::default(),
            preparation: None,
            planning: None,
            planning_context: None,
            executor: None,
            capture: None,
            screen: None,
            screen_texture: None,
            input_ready_at: None,
            selected_image: None,
            selected_redactions: Vec::new(),
            output: None,
            output_size: None,
            tab: Tab::Task,
            message: String::new(),
            unseen: false,
            focused: None,
            presented_revision: None,
        }
    }

    pub(crate) fn pending(&self) -> bool {
        self.capture.is_some()
            || self.preparation.is_some()
            || self.planning.is_some()
            || matches!(
                self.runner.phase(),
                Phase::Planning | Phase::Running | Phase::Stopping
            )
            || self.executor.as_ref().is_some_and(Executor::is_busy)
    }

    pub(crate) fn badge(&self) -> Option<String> {
        let label = if self.capture.is_some() {
            "AI 截图中"
        } else if self.preparation.is_some() || self.planning.is_some() {
            if self.runner.phase() == Phase::Stopped {
                "AI 停止中"
            } else {
                "AI 规划中"
            }
        } else {
            match self.runner.phase() {
                Phase::Running => "AI 执行中",
                Phase::Stopping => "AI 停止中",
                Phase::Ready if self.runner.can_start() => "AI 待开始",
                Phase::Ready if self.unseen => "AI 计划说明",
                Phase::Succeeded if self.unseen => "AI 已完成",
                Phase::Failed if self.unseen => "AI 失败",
                Phase::Stopped if self.unseen => "AI 已停止",
                _ => return None,
            }
        };
        Some(label.into())
    }

    pub(crate) fn mark_seen(&mut self) {
        self.unseen = false;
    }

    pub(crate) fn handle_escape(&mut self, ctx: &egui::Context) -> bool {
        if !ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            return false;
        }
        if let Some(id) = self
            .focused
            .filter(|id| ctx.memory(|memory| memory.has_focus(*id)))
        {
            ctx.input_mut(|input| {
                input.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
            });
            ctx.memory_mut(|memory| memory.surrender_focus(id));
            self.focused = None;
            return true;
        }
        if self.tab == Tab::Connection {
            ctx.input_mut(|input| {
                input.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
            });
            self.key_draft.clear();
            self.tab = Tab::Task;
            return true;
        }
        false
    }

    pub(crate) fn set_codex_program(&mut self, path: PathBuf) {
        if self.pending() {
            return;
        }
        self.draft.codex_path = path;
        self.tab = Tab::Connection;
        self.invalidate();
    }

    fn invalidate(&mut self) {
        self.runner.invalidate();
        self.planning_context = None;
        self.unseen = false;
        self.presented_revision = None;
        self.message.clear();
    }

    fn connection_ready(&self) -> bool {
        self.configured
            && self.draft == self.config
            && self.key_draft.is_empty()
            && self.config.validate().is_ok()
    }

    fn generate(&mut self, ctx: &egui::Context) {
        if self.pending() {
            return;
        }
        if !self.connection_ready() {
            self.tab = Tab::Connection;
            self.message = "请先保存连接设置；密钥仅保存在 Windows 凭据管理器".into();
            return;
        }
        if self.task.trim().is_empty() || self.task.len() > 16 * 1024 {
            self.message = "请先描述任务，长度不能超过 16 KB".into();
            return;
        }
        let revision = match self.runner.try_begin_planning() {
            Ok(revision) => revision,
            Err(error) => {
                self.message = error;
                return;
            }
        };
        self.message.clear();
        self.unseen = false;
        self.presented_revision = None;
        self.planning_context = None;
        let (sender, receiver) = mpsc::channel();
        let repaint = ctx.clone();
        match std::thread::Builder::new()
            .name("ai-plan-context".into())
            .spawn(move || {
                let result = ai_assistant_platform::read_status_checked();
                let _ = sender.send(result);
                repaint.request_repaint();
            }) {
            Ok(_) => self.preparation = Some(ContextJob { revision, receiver }),
            Err(_) => {
                self.runner
                    .planning_failed(revision, "无法启动本机状态读取".into());
                self.unseen = true;
            }
        }
    }

    fn start(&mut self) {
        if self.pending() {
            return;
        }
        if let Err(error) = self.runner.start(self.runner.revision()) {
            self.message = error;
        } else {
            self.executor = None;
            self.input_ready_at = None;
            self.message.clear();
            self.unseen = false;
        }
    }

    pub(crate) fn stop(&mut self) {
        if let Some(capture) = &self.capture {
            capture.cancel.store(true, Ordering::Release);
        }
        if let Some(planning) = &self.planning {
            planning.cancel();
        }
        if let Some(executor) = &self.executor {
            executor.cancel();
        }
        self.runner.stop();
        self.message.clear();
    }

    fn desktop_plan(&self) -> bool {
        self.runner
            .plan()
            .is_some_and(|plan| plan.steps.iter().any(|step| step.action.is_desktop_input()))
    }

    fn hide_island(&self) -> bool {
        self.capture
            .as_ref()
            .is_some_and(|job| Instant::now() + Duration::from_millis(250) >= job.due)
            || self.desktop_plan()
                && matches!(self.runner.phase(), Phase::Running | Phase::Stopping)
                && self.executor.as_ref().is_some_and(Executor::desktop_armed)
    }

    fn mark_overlay_hidden(&mut self) {
        let now = Instant::now();
        if let Some(job) = &mut self.capture {
            job.hidden_at.get_or_insert(now);
        }
        if self.desktop_plan() && self.executor.as_ref().is_some_and(Executor::desktop_armed) {
            self.input_ready_at
                .get_or_insert(now + Duration::from_millis(250));
        }
    }

    fn overlay_unavailable(&mut self) {
        if self.capture.take().is_some() {
            self.message = "当前窗口无法完成截图隐藏，已取消本次截图".into();
            self.unseen = true;
        }
        if self.desktop_plan() && matches!(self.runner.phase(), Phase::Running | Phase::Stopping) {
            self.stop();
            self.message = "当前窗口无法完成隐藏，未放行桌面输入；请重新打开岛仔后再试".into();
        }
    }

    fn begin_capture(&mut self) {
        if self.pending() {
            return;
        }
        self.invalidate();
        self.screen = None;
        self.screen_texture = None;
        self.capture = Some(CaptureJob {
            due: Instant::now() + Duration::from_secs(3),
            hidden_at: None,
            cancel: Arc::new(AtomicBool::new(false)),
            receiver: None,
        });
        self.message = "请在 3 秒内切到要识别和操作的窗口；随后只截取该窗口".into();
    }

    fn poll_capture(&mut self, ctx: &egui::Context) {
        let Some(job) = &mut self.capture else {
            return;
        };
        if job.receiver.is_none() {
            if job.cancel.load(Ordering::Acquire) {
                self.capture = None;
                self.message = "已取消截图".into();
                return;
            }
            if Instant::now() < job.due
                || !job
                    .hidden_at
                    .is_some_and(|at| at.elapsed() >= Duration::from_millis(250))
            {
                ctx.request_repaint_after(Duration::from_millis(20));
                return;
            }
            let (sender, receiver) = mpsc::channel();
            let cancel = job.cancel.clone();
            let repaint = ctx.clone();
            match std::thread::Builder::new()
                .name("ai-window-capture".into())
                .spawn(move || {
                    let result = ai_assistant_desktop::capture_sync(&cancel);
                    let _ = sender.send(result);
                    repaint.request_repaint();
                }) {
                Ok(_) => job.receiver = Some(receiver),
                Err(_) => {
                    self.capture = None;
                    self.message = "无法启动窗口截图".into();
                    return;
                }
            }
        }
        let result = match job.receiver.as_ref().unwrap().try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("窗口截图意外结束".into())),
            Err(mpsc::TryRecvError::Empty) => None,
        };
        if let Some(result) = result {
            let cancelled = job.cancel.load(Ordering::Acquire);
            self.capture = None;
            self.message = if cancelled {
                "已取消截图".into()
            } else {
                match result {
                    Ok(snapshot) => {
                        self.screen = Some(Arc::new(snapshot));
                        "截图已就绪；请预览，生成计划时将这张截图发送给所选模型".into()
                    }
                    Err(error) => error,
                }
            };
            self.unseen = true;
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        self.poll_capture(ctx);
        let old_phase = self.runner.phase();
        if self.executor.as_ref().is_some_and(Executor::stop_requested)
            && self.runner.phase() == Phase::Running
        {
            self.runner.stop();
        }
        // Collect the previous real receipt before considering another action.
        let events = self
            .executor
            .as_mut()
            .map(Executor::poll)
            .unwrap_or_default();
        for event in events {
            let receipt = event
                .result
                .as_ref()
                .map(|output| output.summary.clone())
                .map_err(Clone::clone);
            if self.runner.complete_step(&event.dispatch, receipt) {
                if let Ok(output) = event.result {
                    if let Some(path) = output.output_file {
                        self.output = Some(path);
                        self.output_size = output.output_size;
                    }
                }
            }
        }
        let prepared = self
            .preparation
            .as_ref()
            .and_then(|job| match job.receiver.try_recv() {
                Ok(result) => Some((job.revision, result)),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some((job.revision, Err("本机状态读取意外结束".into())))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            });
        if let Some((revision, result)) = prepared {
            self.preparation = None;
            if revision == self.runner.revision() && self.runner.phase() == Phase::Planning {
                match result {
                    Ok(status) => {
                        let mut context = PlanningContext::new(
                            status
                                .displays
                                .into_iter()
                                .filter(|display| display.level.is_some())
                                .map(|display| DisplayTarget {
                                    id: display.id,
                                    label: display.name,
                                })
                                .collect(),
                            self.selected_image.is_some(),
                        );
                        context.screen = self.screen.as_ref().map(|screen| screen.context.clone());
                        match ai_assistant_provider::begin(
                            &self.config,
                            &self.task,
                            context.clone(),
                            self.screen.clone(),
                            revision,
                        ) {
                            Ok(job) => {
                                self.planning_context = Some(context);
                                self.planning = Some(job);
                            }
                            Err(error) => {
                                self.runner.planning_failed(revision, error);
                            }
                        }
                    }
                    Err(error) => {
                        self.runner.planning_failed(revision, error);
                    }
                }
            }
        }
        let planned = self.planning.as_mut().and_then(PlanningJob::poll);
        if let Some(planned) = planned {
            self.planning = None;
            match planned.result {
                Ok(plan) => {
                    if let Some(context) = &self.planning_context {
                        if let Err(error) = self.runner.accept_plan(planned.revision, plan, context)
                        {
                            self.runner.planning_failed(planned.revision, error);
                        }
                    }
                }
                Err(error) => {
                    self.runner.planning_failed(planned.revision, error);
                }
            }
        }
        if self.runner.phase() == Phase::Running
            && !self.executor.as_ref().is_some_and(Executor::is_busy)
        {
            if let Some(dispatch) = self.runner.next_step() {
                let context = ExecutionContext {
                    selected_image: self.selected_image.clone(),
                    selected_redactions: self.selected_redactions.clone(),
                    screen: self.screen.clone(),
                    desktop_required: self.desktop_plan(),
                    allowed_display_ids: self
                        .planning_context
                        .as_ref()
                        .map(|context| {
                            context
                                .displays
                                .iter()
                                .map(|display| display.id.clone())
                                .collect()
                        })
                        .unwrap_or_default(),
                };
                let executor = self
                    .executor
                    .get_or_insert_with(|| Executor::new(ctx.clone()));
                if let Err(error) = executor.submit(dispatch.clone(), context) {
                    self.runner.complete_step(&dispatch, Err(error));
                }
            }
        }
        if self.input_ready_at.is_some_and(|at| Instant::now() >= at) {
            if let Some(executor) = &self.executor {
                executor.release_desktop_input();
            }
        }
        if !matches!(self.runner.phase(), Phase::Running | Phase::Stopping)
            && !self.executor.as_ref().is_some_and(Executor::is_busy)
        {
            self.executor = None;
            self.input_ready_at = None;
        }
        if old_phase != self.runner.phase()
            && matches!(
                self.runner.phase(),
                Phase::Ready | Phase::Succeeded | Phase::Failed | Phase::Stopped
            )
        {
            self.unseen = true;
        }
        if self.pending() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn use_image(&mut self, source: Arc<LoadedImage>, redactions: Vec<Redaction>) {
        if self.pending() {
            return;
        }
        self.selected_image = Some(source);
        self.selected_redactions = redactions;
        self.invalidate();
        self.message = "已保存本次图片与打码快照；重新选图或改打码后需再次点击使用".into();
    }

    fn save_connection(&mut self) {
        if self.pending() {
            return;
        }
        self.invalidate();
        let result = (|| {
            self.draft.validate()?;
            if self.draft.provider == ProviderKind::DeepSeek {
                if self.key_draft.trim().is_empty() {
                    // This checks local credential presence only, never model connectivity.
                    let _key = crate::ai_assistant_secrets::load(&self.draft.credential_slot)?;
                } else {
                    crate::ai_assistant_secrets::save(
                        &self.draft.credential_slot,
                        &self.key_draft,
                    )?;
                }
            }
            self.draft.save()?;
            Ok::<(), String>(())
        })();
        self.key_draft.clear();
        match result {
            Ok(()) => {
                self.config = self.draft.clone();
                self.configured = true;
                self.message = "设置已保存；尚未验证模型连接，请回任务生成计划".into();
            }
            Err(error) => self.message = error,
        }
    }

    fn draw(
        &mut self,
        c: &Card,
        cmds: &mut Vec<Cmd>,
        source: Option<Arc<LoadedImage>>,
        redactions: Vec<Redaction>,
    ) -> Interaction {
        let mut interaction = Interaction::default();
        for (index, tab, label) in [
            (0, Tab::Task, "任务"),
            (1, Tab::Connection, "连接"),
            (2, Tab::Screen, "屏幕"),
            (3, Tab::Results, "结果"),
        ] {
            let label = format!("{}{}", if self.tab == tab { "• " } else { "" }, label);
            if button(
                c,
                43.0 + index as f32 * 85.25,
                40.0,
                77.25,
                &label,
                ("ai-tab", index),
                true,
            ) {
                self.tab = tab;
                self.focused = None;
            }
        }
        match self.tab {
            Tab::Task => self.draw_task(c, cmds, source, redactions, &mut interaction),
            Tab::Connection => self.draw_connection(c, cmds, &mut interaction),
            Tab::Screen => self.draw_screen(c),
            Tab::Results => self.draw_results(c, cmds),
        }
        note(
            c,
            336.0,
            "Ctrl+Alt+F10 停止输入 · 所选截图将发送给 AI",
            theme::GRAY,
            9.5,
        );
        if c.live {
            self.mark_seen();
        }
        interaction
    }

    fn draw_task(
        &mut self,
        c: &Card,
        cmds: &mut Vec<Cmd>,
        source: Option<Arc<LoadedImage>>,
        redactions: Vec<Redaction>,
        interaction: &mut Interaction,
    ) {
        let busy = self.pending();
        let response = input(
            c,
            &mut self.task,
            [43.0, 74.0, 333.0, 45.0],
            "ai-task",
            "描述任务，例如：音量调到 25%，打开计算器",
            true,
            false,
            !busy,
        );
        self.track_input(&response, interaction);
        if response.changed() {
            self.invalidate();
        }
        if button(c, 43.0, 127.0, 104.0, "图片工具", "ai-image-tools", !busy) {
            interaction.open_images = true;
        }
        if button(
            c,
            155.0,
            127.0,
            133.0,
            "使用当前图片",
            "ai-use-image",
            !busy && source.is_some(),
        ) {
            self.use_image(source.unwrap(), redactions);
        }
        if button(
            c,
            296.0,
            127.0,
            80.0,
            "移除图片",
            "ai-clear-image",
            !busy && self.selected_image.is_some(),
        ) {
            self.selected_image = None;
            self.selected_redactions.clear();
            self.invalidate();
        }
        let selected = self
            .selected_image
            .as_ref()
            .map(|image| {
                format!(
                    "本次图片：{} · 打码 {} 处",
                    filename(&image.source_path),
                    self.selected_redactions.len()
                )
            })
            .unwrap_or_else(|| "未选择本次图片；不会自动读取屏幕或文件".into());
        note(c, 168.0, &selected, theme::GRAY, 10.0);
        let attachment = self
            .screen
            .as_ref()
            .map(|screen| {
                format!(
                    "截图：{} · {} × {} · 生成时发送",
                    screen.context.target_label, screen.context.width, screen.context.height
                )
            })
            .unwrap_or_else(|| "截图识别与键鼠操作：先到“屏幕”选择目标窗口".into());
        note(c, 183.0, &attachment, theme::GRAY, 9.5);
        let mut ui = panel(c, "ai-plan-panel", [43.0, 193.0, 333.0, 101.0]);
        ScrollArea::vertical()
            .id_salt("ai-plan-scroll")
            .max_height(101.0 * c.s)
            .auto_shrink([false, false])
            .show(&mut ui, |ui| {
                if !self.message.is_empty() {
                    wrapped(ui, &self.message, theme::CYAN);
                }
                wrapped(ui, phase_label(self.runner.phase()), theme::GRAY);
                if !self.runner.message().is_empty() {
                    wrapped(ui, self.runner.message(), theme::GRAY);
                }
                if let Some(plan) = self.runner.plan() {
                    wrapped(ui, &plan.summary, theme::WHITE);
                    if self.desktop_plan() {
                        wrapped(ui, "执行输入时小岛暂时隐藏。按 Ctrl+Alt+F10 随时停止后续输入，已生效的操作不会撤销。", theme::CYAN);
                    }
                    for (index, step) in plan.steps.iter().enumerate() {
                        ui.add_space(4.0);
                        wrapped(
                            ui,
                            &format!(
                                "{}. {}",
                                index + 1,
                                action_detail(&step.action, self.planning_context.as_ref())
                            ),
                            theme::CYAN,
                        );
                        wrapped(ui, &step.description, theme::WHITE);
                        if let Some(result) = self.runner.results().get(index) {
                            if result.status != StepStatus::Pending {
                                wrapped(
                                    ui,
                                    &format!("{} {}", step_label(result.status), result.message),
                                    result_color(result.status),
                                );
                            }
                        }
                    }
                    if plan.steps.is_empty() {
                        wrapped(
                            ui,
                            "此任务没有可执行步骤，请调整任务后重新生成。",
                            theme::GRAY,
                        );
                    }
                } else if !busy {
                    wrapped(
                        ui,
                        "先生成步骤，检查点击位置、按键和输入文字，再点击开始。输入时小岛暂时隐藏，Ctrl+Alt+F10 停止。",
                        theme::WHITE,
                    );
                }
            });
        if busy {
            if button(
                c,
                43.0,
                302.0,
                333.0,
                "停止（已开始的操作以实际结果为准）",
                "ai-stop",
                self.runner.phase() != Phase::Stopping && self.runner.phase() != Phase::Stopped,
            ) {
                self.stop();
            }
        } else {
            let label = if self.connection_ready() {
                "生成计划 · Ctrl+Enter"
            } else {
                "去连接"
            };
            let generate = button(c, 43.0, 302.0, 162.0, label, "ai-generate", true);
            let keyboard = c.live
                && c.ui
                    .ctx()
                    .input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Enter));
            if generate || keyboard {
                self.generate(c.ui.ctx());
            }
            let reviewed = self.presented_revision == Some(self.runner.revision());
            if button(
                c,
                213.0,
                302.0,
                163.0,
                "开始执行当前计划",
                "ai-start",
                reviewed && self.runner.can_start() && self.connection_ready(),
            ) {
                self.start();
            }
        }
        // A click meant for Stop must not start a newly arrived plan in the same frame.
        if c.live && self.runner.phase() == Phase::Ready {
            self.presented_revision = Some(self.runner.revision());
        }
        let _ = cmds;
    }

    fn draw_screen(&mut self, c: &Card) {
        let busy = self.pending();
        let capture_label = self
            .capture
            .as_ref()
            .map(|job| {
                let left = job
                    .due
                    .saturating_duration_since(Instant::now())
                    .as_secs_f32()
                    .ceil() as u32;
                if left > 0 {
                    format!("{left} 秒后截图 · 点击取消")
                } else {
                    "截图中 · 点击取消".into()
                }
            })
            .unwrap_or_else(|| "3 秒后截取目标窗口".into());
        if button(
            c,
            43.0,
            74.0,
            333.0,
            &capture_label,
            "ai-capture-screen",
            !busy || self.capture.is_some(),
        ) {
            if self.capture.is_some() {
                self.stop();
            } else {
                self.begin_capture();
            }
        }
        note(
            c,
            114.0,
            "点击后切到目标窗口；只截取该窗口当前可见内容",
            theme::GRAY,
            10.0,
        );
        note(
            c,
            129.0,
            "预览后生成计划会发送截图，原图片处理仍在本机",
            theme::GRAY,
            10.0,
        );
        if let Some(screen) = self.screen.clone() {
            if self.screen_texture.is_none() {
                self.screen_texture = Some(c.ui.ctx().load_texture(
                    "ai-selected-window",
                    egui::ColorImage::from_rgba_unmultiplied(
                        [
                            screen.pixels.width() as usize,
                            screen.pixels.height() as usize,
                        ],
                        screen.pixels.as_raw(),
                    ),
                    egui::TextureOptions::LINEAR,
                ));
            }
            let area = c.rect(43.0, 139.0, 333.0, 123.0);
            let aspect = screen.context.width as f32 / screen.context.height as f32;
            let size = egui::vec2(
                area.width().min(area.height() * aspect),
                area.height().min(area.width() / aspect),
            );
            let rect = egui::Rect::from_center_size(area.center(), size);
            c.painter.image(
                self.screen_texture.as_ref().unwrap().id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            if let Some(plan) = self.runner.plan() {
                for (i, step) in plan.steps.iter().enumerate() {
                    let point = match step.action {
                        ToolAction::MouseMove { x, y }
                        | ToolAction::MouseClick { x, y, .. }
                        | ToolAction::MouseScroll { x, y, .. } => Some((x, y)),
                        _ => None,
                    };
                    if let Some((x, y)) = point {
                        let p = rect.min
                            + egui::vec2(
                                (x as f32 + 0.5) / screen.context.width as f32 * rect.width(),
                                (y as f32 + 0.5) / screen.context.height as f32 * rect.height(),
                            );
                        c.painter.circle_filled(p, 8.0 * c.s, theme::CYAN);
                        c.painter.text(
                            p,
                            egui::Align2::CENTER_CENTER,
                            (i + 1).to_string(),
                            c.font(10.0, W::Bold),
                            Color32::BLACK,
                        );
                    }
                }
            }
            note(
                c,
                276.0,
                &format!(
                    "{} · {} × {}",
                    screen.context.target_label, screen.context.width, screen.context.height
                ),
                theme::GRAY,
                10.0,
            );
        } else {
            let mut ui = panel(c, "ai-screen-message", [43.0, 146.0, 333.0, 142.0]);
            wrapped(
                &mut ui,
                if self.message.is_empty() {
                    "尚未选择截图。没有截图时仍可使用原有系统和图片工具，模型不能生成鼠标键盘操作。"
                } else {
                    &self.message
                },
                theme::WHITE,
            );
        }
        if busy {
            if button(
                c,
                43.0,
                302.0,
                333.0,
                "停止当前任务",
                "ai-screen-stop",
                true,
            ) {
                self.stop();
            }
            return;
        }
        if button(
            c,
            43.0,
            302.0,
            162.0,
            "移除截图",
            "ai-clear-screen",
            !busy && self.screen.is_some(),
        ) {
            self.screen = None;
            self.screen_texture = None;
            self.invalidate();
        }
        if button(c, 213.0, 302.0, 163.0, "回到任务", "ai-screen-back", true) {
            self.tab = Tab::Task;
        }
    }

    fn track_input(&mut self, response: &egui::Response, interaction: &mut Interaction) {
        if response.has_focus() {
            self.focused = Some(response.id);
            interaction.editing = true;
        }
        if response.gained_focus() {
            interaction.request_focus = true;
        }
    }

    fn draw_connection(&mut self, c: &Card, cmds: &mut Vec<Cmd>, interaction: &mut Interaction) {
        let busy = self.pending();
        let mut ui = panel(c, "ai-connection-panel", [43.0, 74.0, 333.0, 218.0]);
        let mut choose = false;
        let mut changed = false;
        ScrollArea::vertical().id_salt("ai-connection-scroll").max_height(218.0*c.s).auto_shrink([false,false]).show(&mut ui,|ui| {
            ui.add_enabled_ui(!busy&&c.live,|ui| {
                ui.horizontal(|ui| {
                    changed|=ui.selectable_value(&mut self.draft.provider,ProviderKind::DeepSeek,"DeepSeek").changed();
                    changed|=ui.selectable_value(&mut self.draft.provider,ProviderKind::CodexCli,"Codex CLI").changed();
                });
                match self.draft.provider {
                    ProviderKind::DeepSeek=>{
                        wrapped(ui,"HTTPS 接口地址",theme::GRAY);
                        let response=ui.add(egui::TextEdit::singleline(&mut self.draft.endpoint).id(Id::new("ai-endpoint")).desired_width(f32::INFINITY));
                        changed|=response.changed(); self.track_input(&response,interaction);
                        wrapped(ui,"模型名称",theme::GRAY);
                        let response=ui.add(egui::TextEdit::singleline(&mut self.draft.model).id(Id::new("ai-model")).desired_width(f32::INFINITY));
                        changed|=response.changed(); self.track_input(&response,interaction);
                        wrapped(ui,"API Key（留空保留已保存凭据）",theme::GRAY);
                        let response=ui.add(egui::TextEdit::singleline(&mut self.key_draft).id(Id::new("ai-api-key")).password(true).hint_text("输入后点击保存；不会读取额度账户的 Key").desired_width(f32::INFINITY));
                        changed|=response.changed(); self.track_input(&response,interaction);
                        wrapped(ui,"密钥使用独立 Windows 凭据条目，不显示已保存明文。",theme::GRAY);
                    }
                    ProviderKind::CodexCli=>{
                        wrapped(ui,"Codex CLI 程序完整路径",theme::GRAY);
                        let mut program=self.draft.codex_path.to_string_lossy().into_owned();
                        let response=ui.add(egui::TextEdit::singleline(&mut program).id(Id::new("ai-codex-path")).hint_text("请选择真实 codex.exe，不能使用 cmd/bat").desired_width(f32::INFINITY));
                        if response.changed(){self.draft.codex_path=PathBuf::from(program);changed=true;}
                        self.track_input(&response,interaction);
                        choose=ui.button("选择 Codex 程序…").clicked();
                        wrapped(ui,"模型名称（可留空使用 CLI 默认）",theme::GRAY);
                        let response=ui.add(egui::TextEdit::singleline(&mut self.draft.codex_model).id(Id::new("ai-codex-model")).desired_width(f32::INFINITY));
                        changed|=response.changed(); self.track_input(&response,interaction);
                        wrapped(ui,"复用 CLI 自己的登录。生成计划时检查版本与工具隔离；不兼容时停止，不会放宽为命令执行。",theme::GRAY);
                    }
                }
            });
            if !self.message.is_empty(){wrapped(ui,&self.message,theme::CYAN);}
            wrapped(ui,"保存配置不代表已连通模型；真实结果以生成计划的反馈为准。",theme::GRAY);
            wrapped(ui,&format!("{PRIVACY}；{BILLING}。截图需手动选择；图片工具原图不上传，不自动读取个人文档。"),theme::GRAY);
        });
        if changed {
            self.invalidate();
        }
        if choose {
            cmds.push(Cmd::ChooseAiProgram);
        }
        if busy {
            if button(
                c,
                43.0,
                302.0,
                333.0,
                "停止当前任务",
                "ai-connection-stop",
                true,
            ) {
                self.stop();
            }
            return;
        }
        if button(
            c,
            43.0,
            302.0,
            162.0,
            "保存连接设置",
            "ai-save-connection",
            !busy,
        ) {
            self.save_connection();
        }
        if button(
            c,
            213.0,
            302.0,
            163.0,
            "回到任务",
            "ai-connection-back",
            true,
        ) {
            self.key_draft.clear();
            self.tab = Tab::Task;
        }
    }

    fn draw_results(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        let mut ui = panel(c, "ai-results-panel", [43.0, 76.0, 333.0, 216.0]);
        ScrollArea::vertical()
            .id_salt("ai-results-scroll")
            .max_height(216.0 * c.s)
            .auto_shrink([false, false])
            .show(&mut ui, |ui| {
                wrapped(ui, "本机执行报告", theme::CYAN);
                wrapped(ui, phase_label(self.runner.phase()), theme::GRAY);
                if !self.runner.message().is_empty() {
                    wrapped(ui, self.runner.message(), theme::WHITE);
                }
                if self.runner.results().is_empty() {
                    wrapped(
                        ui,
                        "尚无执行回执。生成计划后仍需亲自点击开始。",
                        theme::WHITE,
                    );
                }
                for result in self.runner.results() {
                    ui.add_space(5.0);
                    let action = self
                        .runner
                        .plan()
                        .and_then(|plan| plan.steps.get(result.index))
                        .map(|step| action_detail(&step.action, self.planning_context.as_ref()))
                        .unwrap_or_default();
                    wrapped(
                        ui,
                        &format!(
                            "{}. {} · {}",
                            result.index + 1,
                            action,
                            step_label(result.status)
                        ),
                        result_color(result.status),
                    );
                    if !result.message.is_empty() {
                        wrapped(ui, &result.message, theme::WHITE);
                    }
                }
                if let Some(path) = &self.output {
                    ui.add_space(8.0);
                    wrapped(
                        ui,
                        &format!(
                            "最近图片结果：{}{}",
                            filename(path),
                            self.output_size
                                .map(|size| format!(" · {}", bytes(size)))
                                .unwrap_or_default()
                        ),
                        theme::CYAN,
                    );
                    wrapped(ui, &path.display().to_string(), theme::GRAY);
                }
                if !self.message.is_empty() {
                    wrapped(ui, &self.message, theme::GRAY);
                }
            });
        let exists = self.output.as_ref().is_some_and(|path| path.is_file());
        if self.pending() {
            if button(
                c,
                43.0,
                302.0,
                333.0,
                "停止当前任务",
                "ai-results-stop",
                true,
            ) {
                self.stop();
            }
            return;
        }
        if button(
            c,
            43.0,
            302.0,
            162.0,
            "打开最近结果",
            "ai-open-result",
            exists,
        ) {
            cmds.push(Cmd::Open(self.output.clone().unwrap()));
        }
        if button(
            c,
            213.0,
            302.0,
            163.0,
            "在文件夹中显示",
            "ai-reveal-result",
            exists,
        ) {
            cmds.push(Cmd::Reveal(self.output.clone().unwrap()));
        }
    }
}

#[derive(Default)]
struct Interaction {
    editing: bool,
    request_focus: bool,
    open_images: bool,
}

impl App {
    pub(crate) fn draw_ai_assistant(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        let interaction = self.ai_tools.draw(
            c,
            cmds,
            self.image_tools.source.clone(),
            self.image_tools.redactions.clone(),
        );
        if c.live {
            self.controls.editing = interaction.editing;
            if interaction.request_focus {
                cmds.push(Cmd::Focus);
            }
            if interaction.open_images {
                self.show_image_tools();
            }
        }
    }

    pub(crate) fn poll_ai_assistant(&mut self, ctx: &egui::Context) {
        self.ai_tools.poll(ctx);
    }

    pub fn ai_overlay_hidden(&self) -> bool {
        self.ai_tools.hide_island()
    }

    pub fn ai_overlay_hidden_applied(&mut self) {
        self.ai_tools.mark_overlay_hidden();
    }
    pub fn ai_overlay_unavailable(&mut self) {
        self.ai_tools.overlay_unavailable();
    }
}

fn panel(c: &Card, id: &str, bounds: [f32; 4]) -> Ui {
    let [x, y, width, height] = bounds;
    let rect = c.rect(x, y, width, height);
    let mut ui = Ui::new(
        c.ui.ctx().clone(),
        Id::new((id, c.live)),
        UiBuilder::new()
            .layer_id(c.painter.layer_id())
            .max_rect(rect)
            .style(c.ui.style().clone()),
    );
    ui.set_clip_rect(rect.intersect(c.painter.clip_rect()));
    ui.set_opacity(c.painter.opacity());
    ui.style_mut().override_font_id = Some(c.font(10.5, W::Regular));
    if !c.live {
        ui.disable();
    }
    ui
}

fn input(
    c: &Card,
    value: &mut String,
    bounds: [f32; 4],
    id: &str,
    hint: &str,
    multiline: bool,
    password: bool,
    enabled: bool,
) -> egui::Response {
    let mut ui = panel(c, id, bounds);
    let rect = ui.max_rect();
    if !enabled {
        ui.disable();
    }
    let edit = if multiline {
        egui::TextEdit::multiline(value).desired_rows(2)
    } else {
        egui::TextEdit::singleline(value)
    };
    ui.put(
        rect,
        edit.id(Id::new(id))
            .font(c.font(11.0, W::Regular))
            .hint_text(hint)
            .password(password)
            .char_limit(8000),
    )
}

fn note(c: &Card, y: f32, text: &str, color: Color32, size: f32) {
    c.text(
        43.0,
        y,
        &c.fit(text, size, W::Regular, 333.0),
        size,
        W::Regular,
        color,
        H::Left,
    );
    c.hit(43.0, y - 11.0, 333.0, 14.0, ("ai-note", y.to_bits()))
        .on_hover_text(text);
}

fn wrapped(ui: &mut Ui, text: &str, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
}

fn filename(path: &std::path::Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn bytes(size: u64) -> String {
    if size < 1024 {
        format!("{size} B")
    } else if size < 1024 * 1024 {
        format!("{:.1} KB", size as f64 / 1024.0)
    } else {
        format!("{:.2} MB", size as f64 / (1024.0 * 1024.0))
    }
}

fn phase_label(phase: Phase) -> &'static str {
    match phase {
        Phase::Idle => "等待任务",
        Phase::Planning => "正在读取可用设备并生成计划；尚未执行",
        Phase::Ready => "计划已生成；尚未执行",
        Phase::Running => "正在执行；仅使用当前批准的步骤",
        Phase::Stopping => "正在停止，等待已开始操作的实际回执",
        Phase::Succeeded => "全部步骤已返回成功回执",
        Phase::Failed => "操作未完成，请阅读失败原因",
        Phase::Stopped => "已停止，后续步骤不会执行",
    }
}

fn step_label(status: StepStatus) -> &'static str {
    match status {
        StepStatus::Pending => "未执行",
        StepStatus::Running => "执行中",
        StepStatus::Succeeded => "成功",
        StepStatus::Failed => "失败",
        StepStatus::Skipped => "未执行",
    }
}

fn result_color(status: StepStatus) -> Color32 {
    match status {
        StepStatus::Failed => theme::RED,
        StepStatus::Succeeded => theme::CYAN,
        _ => theme::GRAY,
    }
}

fn action_detail(action: &ToolAction, context: Option<&PlanningContext>) -> String {
    let detail = match action {
        ToolAction::ReadStatus => String::new(),
        ToolAction::SetVolume { percent } => format!("{percent}%"),
        ToolAction::SetMute { muted } => if *muted { "静音" } else { "取消静音" }.into(),
        ToolAction::SetBrightness {
            display_id,
            percent,
        } => {
            let label = context
                .and_then(|context| {
                    context
                        .displays
                        .iter()
                        .find(|display| &display.id == display_id)
                })
                .map(|display| display.label.as_str())
                .unwrap_or(display_id);
            format!("{label} · {percent}%")
        }
        ToolAction::ProcessImage { preset } => match preset {
            ImagePreset::Archive => "PNG · 原尺寸",
            ImagePreset::Share => "JPEG 80 · 最长边1920",
            ImagePreset::Web => "无损 WebP · 最长边1280",
        }
        .into(),
        ToolAction::OpenTarget { target_id } => match target_id.as_str() {
            "calculator" => "计算器",
            "notepad" => "记事本",
            "settings" => "Windows 设置",
            "explorer" => "资源管理器",
            _ => "未开放目标",
        }
        .into(),
        ToolAction::MouseMove { x, y } => format!("截图像素 ({x}, {y})"),
        ToolAction::MouseClick {
            x,
            y,
            button,
            count,
        } => format!(
            "截图像素 ({x}, {y}) · {} · {}",
            match button {
                ai_assistant::MouseButton::Left => "左键",
                ai_assistant::MouseButton::Right => "右键",
                ai_assistant::MouseButton::Middle => "中键",
            },
            if *count == 2 { "双击" } else { "单击" }
        ),
        ToolAction::MouseScroll { x, y, ticks } => format!(
            "截图像素 ({x}, {y}) · {} {} 格",
            if *ticks > 0 { "向上" } else { "向下" },
            ticks.unsigned_abs()
        ),
        ToolAction::TypeText { text } => format!("“{text}”"),
        ToolAction::KeyPress { key } => key.label().into(),
        ToolAction::Wait { milliseconds } => format!("{milliseconds} 毫秒"),
    };
    if detail.is_empty() {
        action.label().into()
    } else {
        format!("{} · {}", action.label(), detail)
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use crate::ai_assistant::{Plan, Step};

    /// A validated plan without a provider request, credentials, or local execution.
    pub(crate) fn ready_state() -> State {
        let mut state = State::new(AssistantConfig::default(), false);
        let revision = state.runner.begin_planning();
        let context = PlanningContext::default();
        state
            .runner
            .accept_plan(
                revision,
                Plan {
                    summary: "检查".into(),
                    steps: vec![Step {
                        description: "读取状态".into(),
                        action: ToolAction::ReadStatus,
                    }],
                },
                &context,
            )
            .unwrap();
        state.planning_context = Some(context);
        state
    }

    pub(crate) fn assert_waiting_for_start(state: &State) {
        assert_eq!(state.runner.phase(), Phase::Ready);
        assert!(
            state.executor.is_none(),
            "opening a badge must not create an executor"
        );
        assert!(!state.pending());
        assert!(state
            .runner
            .results()
            .iter()
            .all(|result| result.status == StepStatus::Pending));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draw the real controls without App::frame, which would poll native work.
    struct DrawFixture {
        ctx: egui::Context,
        state: State,
        scale: f32,
        light: bool,
        time: f64,
        shapes: Vec<egui::epaint::ClippedShape>,
        commands: Vec<Cmd>,
    }

    impl DrawFixture {
        fn new(state: State, scale: f32, light: bool) -> Self {
            let ctx = egui::Context::default();
            theme::load_fonts(&ctx);
            ctx.set_pixels_per_point(1.0);
            ctx.set_visuals(egui::Visuals::dark());
            Self {
                ctx,
                state,
                scale,
                light,
                time: 0.0,
                shapes: Vec::new(),
                commands: Vec::new(),
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            self.time += 1.0 / 60.0;
            let bounds = egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(419.0 * self.scale, HEIGHT * self.scale),
            );
            let modifiers = events
                .iter()
                .find_map(|event| match event {
                    egui::Event::Key { modifiers, .. } => Some(*modifiers),
                    _ => None,
                })
                .unwrap_or_default();
            let output = self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    focused: true,
                    time: Some(self.time),
                    modifiers,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::new())
                        .show(ctx, |ui| {
                            let mut card = Card::new(ui, egui::Pos2::ZERO, bounds);
                            card.s = self.scale;
                            card.fill(0.0, 0.0, 419.0, HEIGHT, 12.0, Color32::BLACK);
                            card.centered_text(
                                209.5,
                                15.0,
                                "AI 操作助手",
                                13.0,
                                W::Bold,
                                theme::WHITE,
                                H::Center,
                            );
                            card.centered_text(
                                209.5,
                                29.0,
                                "本地合成预览 · 未调用模型",
                                8.0,
                                W::Regular,
                                theme::GRAY,
                                H::Center,
                            );
                            self.state.draw(&card, &mut self.commands, None, Vec::new());
                            // Reserve the same bottom navigation band as the native panel.
                            card.centered_text(
                                209.5,
                                347.0,
                                "‹        工作台        ›",
                                9.0,
                                W::Regular,
                                theme::GRAY,
                                H::Center,
                            );
                            if self.light {
                                let layer = card.painter.layer_id();
                                let end = crate::skin_paint::shape_count(ctx, layer);
                                crate::skin_paint::recolor_layer(
                                    ctx,
                                    layer,
                                    &[(0, end)],
                                    &crate::skin_paint::CREAM,
                                );
                            }
                        });
                },
            );
            self.shapes = output.shapes;
        }

        fn button(&self, id: &str) -> egui::Response {
            self.ctx
                .read_response(Id::new(("card", true, id)))
                .unwrap_or_else(|| panic!("missing AI button: {id}"))
        }

        fn click(&mut self, id: &str) {
            let pos = self.button(id).interact_rect.center();
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.frame(vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }]);
            }
        }

        fn assert_safe(&self, response: egui::Response) {
            let rect = response.interact_rect;
            assert!(
                rect.width() > 5.0 && rect.height() > 5.0,
                "control must remain visible: {rect:?}"
            );
            assert!(
                rect.left() / self.scale >= 42.0 && rect.right() / self.scale <= 377.0,
                "AI control escaped the content width: {rect:?}"
            );
            assert!(
                rect.top() / self.scale >= 39.0 && rect.bottom() / self.scale < 340.0,
                "AI control entered the navigation band at y=340..354: {rect:?}"
            );
        }

        fn optional_preview(&self, name: &str) {
            let Some(directory) = std::env::var_os("DAOZAI_AI_PREVIEW_DIR") else {
                return;
            };
            let directory = PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            let ppp = self.ctx.pixels_per_point();
            let width = (419.0 * self.scale * ppp).round() as u32;
            let height = (HEIGHT * self.scale * ppp).round() as u32;
            let mut raster = crate::preview_raster::Raster::new(width as usize, height as usize);
            let mut textures = egui::TexturesDelta::default();
            textures.set.push((
                egui::TextureId::default(),
                egui::epaint::ImageDelta::full(
                    self.ctx.fonts(|fonts| fonts.image()),
                    egui::TextureOptions::LINEAR,
                ),
            ));
            raster.update_textures(&textures);
            if let (Some(screen), Some(texture)) = (&self.state.screen, &self.state.screen_texture)
            {
                let mut delta = egui::TexturesDelta::default();
                delta.set.push((
                    texture.id(),
                    egui::epaint::ImageDelta::full(
                        egui::ColorImage::from_rgba_unmultiplied(
                            [
                                screen.pixels.width() as usize,
                                screen.pixels.height() as usize,
                            ],
                            screen.pixels.as_raw(),
                        ),
                        egui::TextureOptions::LINEAR,
                    ),
                ));
                raster.update_textures(&delta);
            }
            raster.draw(&self.ctx.tessellate(self.shapes.clone(), ppp), ppp);
            let mut pixels = Vec::new();
            raster.to_rgba8(&mut pixels);
            image::save_buffer(
                directory.join(format!("{name}.png")),
                &pixels,
                width,
                height,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }

    fn state_with_plan() -> State {
        test_support::ready_state()
    }

    fn state_with_desktop_plan() -> State {
        let mut state = State::new(AssistantConfig::default(), true);
        let screen = Arc::new(ai_assistant_desktop::test_snapshot(640, 360));
        let mut context = PlanningContext::default();
        context.screen = Some(screen.context.clone());
        let revision = state.runner.begin_planning();
        state
            .runner
            .accept_plan(
                revision,
                ai_assistant::Plan {
                    summary: "在选定窗口输入文字".into(),
                    steps: vec![ai_assistant::Step {
                        description: "输入指定文字".into(),
                        action: ToolAction::TypeText {
                            text: "你好 AI".into(),
                        },
                    }],
                },
                &context,
            )
            .unwrap();
        state.screen = Some(screen);
        state.planning_context = Some(context);
        state
    }

    #[test]
    fn capture_waits_for_real_hidden_ack_and_cancel_discards_late_pixels() {
        let ctx = egui::Context::default();
        let mut state = state_with_plan();
        state.begin_capture();
        state.capture.as_mut().unwrap().due = Instant::now() - Duration::from_secs(1);
        state.poll_capture(&ctx);
        assert!(
            state.capture.as_ref().unwrap().receiver.is_none(),
            "elapsed countdown is not host acknowledgement"
        );
        state.mark_overlay_hidden();
        state.poll_capture(&ctx);
        assert!(
            state.capture.as_ref().unwrap().receiver.is_none(),
            "allow the acknowledged hidden frame to settle"
        );
        let (sender, receiver) = mpsc::channel();
        state.capture.as_mut().unwrap().receiver = Some(receiver);
        state.stop();
        sender
            .send(Ok(ai_assistant_desktop::test_snapshot(32, 16)))
            .unwrap();
        state.poll_capture(&ctx);
        assert!(state.capture.is_none() && state.screen.is_none());
        assert!(state.message.contains("取消"));
        assert!(
            !state.runner.can_start(),
            "new capture invalidates the old plan"
        );
    }

    #[test]
    fn desktop_approval_keeps_stop_visible_until_global_stop_is_armed() {
        let mut fixture = DrawFixture::new(state_with_desktop_plan(), 1.0, false);
        fixture.frame(vec![]);
        fixture.frame(vec![]);
        assert!(fixture.state.executor.is_none() && !fixture.state.hide_island());
        fixture.click("ai-start");
        assert_eq!(fixture.state.runner.phase(), Phase::Running);
        assert!(
            !fixture.state.hide_island(),
            "UI Stop stays visible before the global stop key is ready"
        );
        fixture.frame(vec![]);
        fixture.click("ai-stop");
        fixture.state.poll(&fixture.ctx);
        assert_eq!(fixture.state.runner.phase(), Phase::Stopped);
        assert!(fixture.state.executor.is_none());
    }

    #[test]
    fn every_ai_tab_can_stop_before_dispatch_and_missing_host_does_not_hang() {
        for (tab, button_id) in [
            (Tab::Connection, "ai-connection-stop"),
            (Tab::Screen, "ai-screen-stop"),
            (Tab::Results, "ai-results-stop"),
        ] {
            let mut state = state_with_desktop_plan();
            state.start();
            state.tab = tab;
            let mut fixture = DrawFixture::new(state, 1.0, false);
            fixture.frame(vec![]);
            fixture.click(button_id);
            assert_eq!(fixture.state.runner.phase(), Phase::Stopped);
            assert!(fixture.state.executor.is_none());
        }
        let mut state = state_with_desktop_plan();
        state.start();
        state.overlay_unavailable();
        assert_eq!(state.runner.phase(), Phase::Stopped);
        assert!(state.message.contains("未放行"));
        state.begin_capture();
        state.overlay_unavailable();
        assert!(state.capture.is_none() && !state.pending());
        assert!(state.message.contains("取消"));
        let mut original = state_with_plan();
        original.start();
        original.overlay_unavailable();
        assert_eq!(
            original.runner.phase(),
            Phase::Running,
            "original tools do not require native hiding"
        );
    }

    #[test]
    fn ready_plan_poll_never_constructs_executor_or_dispatches() {
        let mut state = state_with_plan();
        state.poll(&egui::Context::default());
        assert!(state.executor.is_none());
        assert_eq!(state.runner.phase(), Phase::Ready);
        assert_eq!(state.runner.results()[0].status, StepStatus::Pending);
    }

    #[test]
    fn editing_task_or_connection_invalidates_ready_approval() {
        let mut state = state_with_plan();
        let old = state.runner.revision();
        state.task = "改为其他任务".into();
        state.invalidate();
        assert!(state.runner.start(old).is_err());
        assert!(!state.runner.can_start());
        assert!(state.planning_context.is_none());
    }

    #[test]
    fn stop_before_poll_prevents_any_local_dispatch() {
        let mut state = state_with_plan();
        state.start();
        state.stop();
        state.poll(&egui::Context::default());
        state.poll(&egui::Context::default());
        assert!(state.executor.is_none());
        assert_eq!(state.runner.phase(), Phase::Stopped);
        assert_eq!(state.runner.results()[0].status, StepStatus::Skipped);
    }

    #[test]
    fn displayed_actions_include_real_arguments_and_unmute_effect() {
        let detail = action_detail(&ToolAction::SetVolume { percent: 25 }, None);
        assert!(detail.contains("25%"));
        assert!(detail.contains("解除静音"));
        assert!(action_detail(
            &ToolAction::ProcessImage {
                preset: ImagePreset::Web
            },
            None
        )
        .contains("1280"));
        let config = serde_json::to_string(&AssistantConfig::default()).unwrap();
        assert!(!config.contains("api_key"));
        let prompt = ai_assistant::planning_prompt("调整音量", &PlanningContext::default());
        assert!(!prompt.contains("source_path"));
        assert!(!prompt.contains("image_url"));
    }

    #[test]
    fn real_ai_buttons_require_start_and_stop_before_poll_prevents_dispatch() {
        let mut fixture = DrawFixture::new(state_with_plan(), 1.0, false);
        fixture.frame(Vec::new()); // Present the unapproved plan at least once.
        fixture.frame(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        }]);
        assert!(
            fixture.state.tab == Tab::Connection,
            "Ctrl+Enter may open configuration, never Start"
        );
        assert_eq!(fixture.state.runner.phase(), Phase::Ready);
        assert!(fixture.state.executor.is_none());
        assert!(fixture.state.planning.is_none() && fixture.state.preparation.is_none());
        // Local fixture configuration only: no credential read, model call, or poll.
        fixture.state.configured = true;
        fixture.state.tab = Tab::Task;
        fixture.frame(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        }]);
        fixture.click("ai-start");
        assert_eq!(fixture.state.runner.phase(), Phase::Running);
        assert!(
            fixture.state.executor.is_none(),
            "drawing Start does not execute a native tool"
        );
        fixture.frame(Vec::new()); // Draw Stop, deliberately without polling.
        fixture.click("ai-stop");
        assert_eq!(fixture.state.runner.phase(), Phase::Stopped);
        fixture.state.poll(&fixture.ctx);
        fixture.state.poll(&fixture.ctx);
        assert!(fixture.state.executor.is_none());
        assert_eq!(
            fixture.state.runner.results()[0].status,
            StepStatus::Skipped
        );
        assert!(fixture.commands.is_empty());
    }

    #[test]
    fn ai_tabs_keep_fields_and_buttons_above_navigation_in_light_dark_and_scaled_cards() {
        for light in [false, true] {
            for scale in [1.0, 1.5, 2.0] {
                let mut state = state_with_plan();
                state.task = "把音量调到25%，然后打开计算器".into();
                let mut fixture = DrawFixture::new(state, scale, light);
                fixture.frame(Vec::new());
                fixture.assert_safe(fixture.ctx.read_response(Id::new("ai-task")).unwrap());
                for id in [
                    "ai-image-tools",
                    "ai-use-image",
                    "ai-clear-image",
                    "ai-generate",
                    "ai-start",
                ] {
                    fixture.assert_safe(fixture.button(id));
                }
                let footer = fixture
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(text)
                            if text.galley.text().starts_with("Ctrl+Alt+F10") =>
                        {
                            Some(text.galley.mesh_bounds.translate(text.pos.to_vec2()))
                        }
                        _ => None,
                    })
                    .expect("actual privacy footer must be drawn");
                assert!(
                    footer.bottom() / scale < 340.0,
                    "privacy footer overlaps native navigation: {footer:?}"
                );

                fixture.state.tab = Tab::Connection;
                fixture.frame(Vec::new());
                for id in ["ai-endpoint", "ai-model", "ai-api-key"] {
                    fixture.assert_safe(fixture.ctx.read_response(Id::new(id)).unwrap());
                }
                for id in ["ai-save-connection", "ai-connection-back"] {
                    fixture.assert_safe(fixture.button(id));
                }
                fixture.state.tab = Tab::Screen;
                fixture.frame(Vec::new());
                for id in ["ai-capture-screen", "ai-clear-screen", "ai-screen-back"] {
                    fixture.assert_safe(fixture.button(id));
                }
                fixture.state.tab = Tab::Results;
                fixture.frame(Vec::new());
                for id in ["ai-open-result", "ai-reveal-result"] {
                    fixture.assert_safe(fixture.button(id));
                }
                assert!(fixture.state.executor.is_none() && fixture.commands.is_empty());
            }
        }
        // Optional artifacts are actual software-rendered egui frames with an explicit
        // local-fixture label. They are not evidence that a provider completed a plan.
        let mut fixture =
            DrawFixture::new(State::new(AssistantConfig::default(), false), 1.0, false);
        fixture.state.task = "把音量调到25%，然后打开计算器".into();
        fixture.frame(Vec::new());
        fixture.optional_preview("ai-task");
        fixture.state.tab = Tab::Connection;
        fixture.frame(Vec::new());
        fixture.optional_preview("ai-connection");
        fixture.state = state_with_desktop_plan();
        fixture.state.task = "在选定窗口输入“你好 AI”".into();
        fixture.frame(Vec::new());
        fixture.frame(Vec::new()); // Show the enabled approval button after presentation.
        fixture.optional_preview("ai-ready");
        fixture.state.tab = Tab::Screen;
        fixture.frame(Vec::new());
        fixture.optional_preview("ai-screen");
    }
}
