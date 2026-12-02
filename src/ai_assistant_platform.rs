//! Execution-only local tools. Constructing the executor performs no device
//! reads, writes, application launches, or image work. Read-only device metadata
//! for planning is collected separately through `read_status_checked`.
//! Every completion belongs to the exact dispatch that started it.

use crate::ai_assistant::{ImagePreset, StepDispatch, ToolAction};
use crate::image_tasks::{
    ImageTasks, LoadedImage, OutputFormat, ProcessRequest, TaskResult, TaskStatus,
};
use eframe::egui;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

const CANCELLED: &str = "操作已取消，未继续执行后续步骤";

/// These capabilities come from the UI's selected image and local device list,
/// never from model-supplied paths or binary image content.
#[derive(Clone, Default)]
pub struct ExecutionContext {
    pub selected_image: Option<Arc<LoadedImage>>,
    pub selected_redactions: Vec<crate::image_tasks::Redaction>,
    pub allowed_display_ids: Vec<String>,
    pub screen: Option<Arc<crate::ai_assistant_desktop::ScreenSnapshot>>,
    pub desktop_required: bool,
}

#[derive(Clone, Debug, Default)]
pub struct LocalStatus {
    pub volume: Option<(u32, bool)>,
    pub displays: Vec<crate::system_controls::Display>,
    pub errors: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ExecutionOutput {
    pub summary: String,
    pub output_file: Option<PathBuf>,
    pub output_size: Option<u64>,
    pub status: Option<LocalStatus>,
}

impl ExecutionOutput {
    fn message(summary: String) -> Self {
        Self {
            summary,
            output_file: None,
            output_size: None,
            status: None,
        }
    }
}

pub struct Event {
    pub dispatch: StepDispatch,
    pub result: Result<ExecutionOutput, String>,
}

struct Job {
    dispatch: StepDispatch,
    context: ExecutionContext,
    cancel: Arc<AtomicBool>,
}

/// At most one AI action is in flight. A cancellation does not free this slot:
/// its real terminal result must first be collected, including encoder cleanup.
pub struct Executor {
    sender: Option<mpsc::SyncSender<Job>>,
    events: mpsc::Receiver<Event>,
    event_sender: mpsc::Sender<Event>,
    active: Option<Arc<AtomicBool>>,
    cancel: Arc<AtomicBool>,
    desktop_armed: Arc<AtomicBool>,
    desktop_released: Arc<AtomicBool>,
    ctx: egui::Context,
}

impl Executor {
    pub fn new(ctx: egui::Context) -> Self {
        let (event_sender, events) = mpsc::channel();
        Self {
            sender: None,
            events,
            event_sender,
            active: None,
            cancel: Arc::new(AtomicBool::new(false)),
            desktop_armed: Arc::new(AtomicBool::new(false)),
            desktop_released: Arc::new(AtomicBool::new(false)),
            ctx,
        }
    }

    /// The caller must obtain this dispatch from the runner after the user
    /// clicks Start. Validation runs again here before any worker receives it.
    pub fn submit(
        &mut self,
        dispatch: StepDispatch,
        context: ExecutionContext,
    ) -> Result<(), String> {
        if self.active.is_some() {
            return Err("上一操作仍在执行或等待取消完成".into());
        }
        validate(&dispatch.action, &context)?;
        if self.sender.is_none() {
            let (sender, receiver) = mpsc::sync_channel::<Job>(1);
            let events = self.event_sender.clone();
            let ctx = self.ctx.clone();
            let armed = self.desktop_armed.clone();
            let released = self.desktop_released.clone();
            std::thread::Builder::new()
                .name("daozai-ai-tools".into())
                .spawn(move || {
                    // Lazily created only for actual image work. All images for
                    // this session share the engine's bounded serial queue.
                    let mut images = None;
                    let mut desktop = None;
                    while let Ok(job) = receiver.recv() {
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            if job.context.desktop_required && desktop.is_none() {
                                let snapshot =
                                    job.context.screen.clone().ok_or("本次计划没有选定截图")?;
                                desktop = Some(crate::ai_assistant_desktop::InputSession::begin(
                                    snapshot,
                                    job.cancel.clone(),
                                )?);
                                armed.store(true, Ordering::Release);
                                ctx.request_repaint();
                            }
                            if job.context.desktop_required {
                                // Keep the registered stop key active while the host
                                // applies its hidden overlay, before sending any input.
                                wait_until_released(&released, &job.cancel)?;
                            }
                            execute(
                                &job.dispatch.action,
                                &job.context,
                                &job.cancel,
                                &mut images,
                                &mut desktop,
                            )
                        }))
                        .unwrap_or_else(|_| {
                            Err("执行意外中止，请核对实际状态；不会自动重试".into())
                        });
                        if events
                            .send(Event {
                                dispatch: job.dispatch,
                                result,
                            })
                            .is_err()
                        {
                            break;
                        }
                        ctx.request_repaint();
                    }
                })
                .map_err(|error| format!("本地执行线程无法启动：{error}"))?;
            self.sender = Some(sender);
        }
        let cancel = self.cancel.clone();
        self.sender
            .as_ref()
            .unwrap()
            .try_send(Job {
                dispatch,
                context,
                cancel: cancel.clone(),
            })
            .map_err(|_| "本地执行线程不可用，请关闭并重新打开助手".to_owned())?;
        self.active = Some(cancel);
        Ok(())
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    pub fn stop_requested(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    pub fn desktop_armed(&self) -> bool {
        self.desktop_armed.load(Ordering::Acquire)
    }
    pub fn release_desktop_input(&self) {
        self.desktop_released.store(true, Ordering::Release);
    }

    pub fn is_busy(&self) -> bool {
        self.active.is_some()
    }

    pub fn poll(&mut self) -> Vec<Event> {
        let events: Vec<_> = self.events.try_iter().collect();
        if !events.is_empty() {
            self.active = None;
        }
        events
    }
}

impl Drop for Executor {
    fn drop(&mut self) {
        self.cancel();
        // Do not block the UI. The worker continues until the image engine has
        // reached a terminal state and removed any unpublished output.
        self.sender.take();
    }
}

fn wait_until_released(released: &AtomicBool, cancel: &AtomicBool) -> Result<(), String> {
    while !released.load(Ordering::Acquire) {
        if cancel.load(Ordering::Acquire) {
            return Err(CANCELLED.into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    if cancel.load(Ordering::Acquire) {
        Err(CANCELLED.into())
    } else {
        Ok(())
    }
}

fn validate(action: &ToolAction, context: &ExecutionContext) -> Result<(), String> {
    if action.is_desktop_input() {
        let screen = context
            .screen
            .as_ref()
            .ok_or("请先明确截取目标窗口并重新生成计划")?;
        if !context.desktop_required {
            return Err("当前批准的计划没有鼠标键盘操作权限".into());
        }
        let mut planning = crate::ai_assistant::PlanningContext::default();
        planning.screen = Some(screen.context.clone());
        return crate::ai_assistant::validate_plan(
            &crate::ai_assistant::Plan {
                summary: "执行前校验".into(),
                steps: vec![crate::ai_assistant::Step {
                    description: "执行已批准的操作".into(),
                    action: action.clone(),
                }],
            },
            &planning,
        );
    }
    match action {
        ToolAction::SetVolume { percent } | ToolAction::SetBrightness { percent, .. }
            if *percent > 100 =>
        {
            Err("百分比必须在 0–100 之间".into())
        }
        ToolAction::SetBrightness { display_id, .. }
            if !context.allowed_display_ids.contains(display_id) =>
        {
            Err("计划中的显示器未获授权，请重新读取状态并生成计划".into())
        }
        ToolAction::ProcessImage { .. } if context.selected_image.is_none() => {
            Err("请先在图片工具中选择并加载图片，再生成计划".into())
        }
        ToolAction::OpenTarget { target_id } => trusted_target(target_id).map(|_| ()),
        ToolAction::ReadStatus
        | ToolAction::SetVolume { .. }
        | ToolAction::SetMute { .. }
        | ToolAction::SetBrightness { .. }
        | ToolAction::ProcessImage { .. } => Ok(()),
        _ => Err("未开放的本机操作".into()),
    }
}

fn execute(
    action: &ToolAction,
    context: &ExecutionContext,
    cancel: &AtomicBool,
    images: &mut Option<ImageTasks>,
    desktop: &mut Option<crate::ai_assistant_desktop::InputSession>,
) -> Result<ExecutionOutput, String> {
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.into());
    }
    validate(action, context)?;
    if action.is_desktop_input() {
        return desktop
            .as_mut()
            .ok_or("本机输入会话未启动")?
            .execute(action)
            .map(ExecutionOutput::message);
    }
    match action {
        ToolAction::ReadStatus => read_status(),
        ToolAction::SetVolume { percent } => set_volume(*percent),
        ToolAction::SetMute { muted } => set_mute(*muted),
        ToolAction::SetBrightness {
            display_id,
            percent,
        } => {
            let observed = crate::system_controls::set_brightness_checked(display_id, *percent)?;
            let current = observed
                .level
                .ok_or("亮度设置请求已发送，但当前读数不可用")?;
            if current != *percent {
                return Err(format!(
                    "{}：亮度请求已发送，请求 {}%，读回 {}%，未确认达到目标值",
                    observed.name, percent, current
                ));
            }
            Ok(ExecutionOutput::message(format!(
                "{}：请求亮度 {}%，读回 {}%",
                observed.name, percent, current
            )))
        }
        ToolAction::ProcessImage { preset } => {
            let source = context
                .selected_image
                .as_ref()
                .ok_or("没有已选择的图片")?
                .clone();
            let mut request = image_request(source, *preset);
            request.redactions = context.selected_redactions.clone();
            if cancel.load(Ordering::Acquire) {
                return Err(CANCELLED.into());
            }
            let tasks = images.get_or_insert_with(ImageTasks::new);
            process_image(tasks, request, cancel)
        }
        ToolAction::OpenTarget { target_id } => {
            let target = trusted_target(target_id)?;
            launch(target)?;
            Ok(ExecutionOutput::message(format!(
                "{}：启动请求已接受（未验证窗口是否就绪）",
                target.label()
            )))
        }
        _ => Err("未开放的本机操作".into()),
    }
}

/// Read-only capability discovery for planning. This must run on a background
/// thread and is not an execution receipt for any plan step.
#[cfg(windows)]
pub fn read_status_checked() -> Result<LocalStatus, String> {
    let mut status = LocalStatus::default();
    match crate::system::audio_status_checked() {
        Ok(audio) => {
            status.volume = Some((audio.percent, audio.muted));
        }
        Err(error) => status.errors.push(error),
    }
    match crate::system_controls::read_displays_checked() {
        Ok(displays) => {
            status.displays = displays;
        }
        Err(error) => status.errors.push(error),
    }
    if status.volume.is_none() && status.displays.is_empty() {
        return Err(status.errors.join("；"));
    }
    Ok(status)
}

fn read_status() -> Result<ExecutionOutput, String> {
    let status = read_status_checked()?;
    let mut lines = Vec::new();
    if let Some((percent, muted)) = status.volume {
        lines.push(format!("音量 {}%；{}", percent, mute_label(muted)));
    }
    for display in &status.displays {
        lines.push(match display.level {
            Some(level) => format!("{}：亮度 {}%", display.name, level),
            None => format!("{}：亮度不可读（{}）", display.name, display.note),
        });
    }
    for error in &status.errors {
        lines.push(format!("读取失败：{error}"));
    }
    let mut output = ExecutionOutput::message(lines.join("\n"));
    output.status = Some(status);
    Ok(output)
}

#[cfg(not(windows))]
pub fn read_status_checked() -> Result<LocalStatus, String> {
    Err("本机系统状态读取仅支持 Windows".into())
}

fn mute_label(muted: bool) -> &'static str {
    if muted {
        "已静音"
    } else {
        "未静音"
    }
}

#[cfg(windows)]
fn set_volume(percent: u32) -> Result<ExecutionOutput, String> {
    let observed = crate::system::set_volume_checked(percent)?;
    if observed.percent != percent || observed.muted {
        return Err(format!(
            "音量与解除静音请求已发送；请求 {}%，读回 {}%，当前{}，未确认达到目标状态",
            percent,
            observed.percent,
            mute_label(observed.muted)
        ));
    }
    Ok(ExecutionOutput::message(format!(
        "音量请求 {}%，读回 {}%；设置音量会解除静音，当前{}",
        percent,
        observed.percent,
        mute_label(observed.muted)
    )))
}

#[cfg(not(windows))]
fn set_volume(_percent: u32) -> Result<ExecutionOutput, String> {
    Err("音量设置仅支持 Windows".into())
}

#[cfg(windows)]
fn set_mute(muted: bool) -> Result<ExecutionOutput, String> {
    let observed = crate::system::set_mute_checked(muted)?;
    if observed.muted != muted {
        return Err(format!(
            "静音请求已发送；请求{}，读回{}，未确认达到目标状态",
            mute_label(muted),
            mute_label(observed.muted)
        ));
    }
    Ok(ExecutionOutput::message(format!(
        "请求{}，读回{}（音量 {}%）",
        mute_label(muted),
        mute_label(observed.muted),
        observed.percent
    )))
}

#[cfg(not(windows))]
fn set_mute(_muted: bool) -> Result<ExecutionOutput, String> {
    Err("静音设置仅支持 Windows".into())
}

fn image_request(source: Arc<LoadedImage>, preset: ImagePreset) -> ProcessRequest {
    let (format, jpeg_quality, max_edge) = match preset {
        ImagePreset::Archive => (OutputFormat::Png, 80, None),
        ImagePreset::Share => (OutputFormat::Jpeg, 80, Some(1920)),
        ImagePreset::Web => (OutputFormat::WebP, 80, Some(1280)),
    };
    ProcessRequest {
        source,
        redactions: Vec::new(),
        format,
        jpeg_quality,
        max_edge,
    }
}

fn process_image(
    tasks: &ImageTasks,
    request: ProcessRequest,
    cancel: &AtomicBool,
) -> Result<ExecutionOutput, String> {
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.into());
    }
    let id = tasks.submit_process(request)?;
    loop {
        if cancel.load(Ordering::Acquire) {
            tasks.cancel(id);
        }
        let snapshot = tasks
            .snapshot(id)
            .ok_or("图片任务状态丢失，请核对结果目录；不会自动重试")?;
        match snapshot.status {
            TaskStatus::Success(TaskResult::Processed(output)) => {
                let metadata = std::fs::metadata(&output.path)
                    .map_err(|error| format!("图片处理已返回，但无法核对输出文件：{error}"))?;
                if !metadata.is_file() || metadata.len() != output.size {
                    return Err("图片处理已返回，但输出文件大小已改变，请核对结果目录".into());
                }
                let result = ExecutionOutput {
                    summary: format!(
                        "副本已保存：{}（{} × {}，{}，{} 字节）；原图保留",
                        output.path.display(),
                        output.width,
                        output.height,
                        output.format.label(),
                        output.size
                    ),
                    output_file: Some(output.path),
                    output_size: Some(output.size),
                    status: None,
                };
                tasks.forget(id);
                return Ok(result);
            }
            TaskStatus::Failed(error) => {
                tasks.forget(id);
                return Err(error);
            }
            TaskStatus::Cancelled => {
                tasks.forget(id);
                return Err(CANCELLED.into());
            }
            TaskStatus::Success(TaskResult::Loaded(_)) => {
                tasks.forget(id);
                return Err("图片引擎返回了意外结果，请核对任务；不会自动重试".into());
            }
            TaskStatus::Queued | TaskStatus::Running { .. } => {
                // Cancellation is cooperative. No timeout turns an in-flight
                // encode into a reported cancellation or permits a retry.
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrustedTarget {
    Calculator,
    Notepad,
    Settings,
    Explorer,
}

impl TrustedTarget {
    fn label(self) -> &'static str {
        match self {
            Self::Calculator => "计算器",
            Self::Notepad => "记事本",
            Self::Settings => "系统设置",
            Self::Explorer => "文件资源管理器",
        }
    }
}

fn trusted_target(id: &str) -> Result<TrustedTarget, String> {
    match id {
        "calculator" => Ok(TrustedTarget::Calculator),
        "notepad" => Ok(TrustedTarget::Notepad),
        "settings" => Ok(TrustedTarget::Settings),
        "explorer" => Ok(TrustedTarget::Explorer),
        _ => Err("该启动目标不在受信任目录中，已拒绝执行".into()),
    }
}

#[cfg(windows)]
fn launch(target: TrustedTarget) -> Result<(), String> {
    use std::os::windows::ffi::OsStringExt;
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::SystemInformation::{GetSystemDirectoryW, GetWindowsDirectoryW};
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

    if target == TrustedTarget::Settings {
        // A literal known URI with no model-supplied parameters.
        let accepted = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                w!("ms-settings:"),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if accepted.0 as isize <= 32 {
            return Err("Windows 未接受系统设置启动请求".into());
        }
        return Ok(());
    }
    let mut directory = [0u16; 32768];
    let length = unsafe {
        if target == TrustedTarget::Explorer {
            GetWindowsDirectoryW(Some(&mut directory))
        } else {
            GetSystemDirectoryW(Some(&mut directory))
        }
    } as usize;
    if length == 0 || length >= directory.len() {
        return Err("无法确定受信任的 Windows 系统目录".into());
    }
    let executable = match target {
        TrustedTarget::Calculator => "calc.exe",
        TrustedTarget::Notepad => "notepad.exe",
        TrustedTarget::Explorer => "explorer.exe",
        TrustedTarget::Settings => unreachable!(),
    };
    let path = PathBuf::from(std::ffi::OsString::from_wide(&directory[..length])).join(executable);
    if !path.is_file() {
        return Err(format!("受信任系统程序不存在：{}", path.display()));
    }
    crate::child_process::spawn(&mut std::process::Command::new(path))
        .map_err(|error| format!("启动请求被拒绝：{error}"))?;
    Ok(())
}

#[cfg(not(windows))]
fn launch(_target: TrustedTarget) -> Result<(), String> {
    Err("打开本机应用仅支持 Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_hidden_barrier_waits_for_host_and_stays_cancellable() {
        let released = Arc::new(AtomicBool::new(false));
        let cancel = Arc::new(AtomicBool::new(false));
        let completed = Arc::new(AtomicBool::new(false));
        let (r, c, done) = (released.clone(), cancel.clone(), completed.clone());
        let worker = std::thread::spawn(move || {
            let result = wait_until_released(&r, &c);
            done.store(true, Ordering::Release);
            result
        });
        std::thread::sleep(Duration::from_millis(25));
        assert!(
            !completed.load(Ordering::Acquire),
            "a stalled host cannot release input"
        );
        cancel.store(true, Ordering::Release);
        assert!(worker.join().unwrap().is_err());
        assert!(wait_until_released(&AtomicBool::new(true), &AtomicBool::new(false)).is_ok());
        assert!(wait_until_released(&AtomicBool::new(true), &AtomicBool::new(true)).is_err());
    }
    use crate::ai_assistant::PlanRevision;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    struct TestDir(PathBuf);
    impl TestDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "daozai-ai-tools-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn wait_image(tasks: &ImageTasks, id: u64) -> TaskResult {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match tasks.snapshot(id).unwrap().status {
                TaskStatus::Success(result) => return result,
                TaskStatus::Failed(error) => panic!("{error}"),
                TaskStatus::Cancelled => panic!("unexpected cancellation"),
                _ => assert!(Instant::now() < deadline, "image task timed out"),
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn selected_image(tasks: &ImageTasks, directory: &TestDir) -> Arc<LoadedImage> {
        let path = directory.0.join("selected.png");
        image::RgbaImage::from_pixel(48, 32, image::Rgba([10, 80, 160, 255]))
            .save(&path)
            .unwrap();
        let id = tasks.submit_load(path).unwrap();
        let TaskResult::Loaded(source) = wait_image(tasks, id) else {
            panic!("expected source")
        };
        tasks.forget(id);
        source
    }

    #[test]
    fn assistant_executor_rejects_paths_arguments_and_unselected_resources() {
        let context = ExecutionContext::default();
        for id in [
            "cmd",
            "powershell",
            "calc.exe",
            "C:\\Windows\\System32\\calc.exe",
            "calculator /x",
            "ms-settings:privacy",
            "../notepad",
        ] {
            assert!(validate(
                &ToolAction::OpenTarget {
                    target_id: id.into()
                },
                &context
            )
            .is_err());
        }
        assert!(validate(&ToolAction::SetVolume { percent: 101 }, &context).is_err());
        assert!(validate(
            &ToolAction::SetBrightness {
                display_id: "unknown".into(),
                percent: 30
            },
            &context
        )
        .is_err());
        assert!(validate(
            &ToolAction::ProcessImage {
                preset: ImagePreset::Share
            },
            &context
        )
        .is_err());
    }

    #[test]
    fn assistant_image_presets_publish_real_files_and_preserve_original() {
        let directory = TestDir::new();
        let tasks = ImageTasks::with_output_dir(directory.0.join("results"));
        let source = selected_image(&tasks, &directory);
        let original = std::fs::read(&source.source_path).unwrap();
        for (preset, extension) in [
            (ImagePreset::Archive, "png"),
            (ImagePreset::Share, "jpg"),
            (ImagePreset::Web, "webp"),
        ] {
            let output = process_image(
                &tasks,
                image_request(source.clone(), preset),
                &AtomicBool::new(false),
            )
            .unwrap();
            let path = output.output_file.unwrap();
            assert_ne!(path, source.source_path);
            assert_eq!(path.extension().unwrap(), extension);
            assert_eq!(
                std::fs::metadata(&path).unwrap().len(),
                output.output_size.unwrap()
            );
            assert_eq!(image::open(path).unwrap().width(), 48);
            assert_eq!(std::fs::read(&source.source_path).unwrap(), original);
        }
    }

    #[test]
    fn assistant_image_presets_match_the_approved_quality_and_dimensions() {
        let directory = TestDir::new();
        let tasks = ImageTasks::with_output_dir(directory.0.join("results"));
        let path = directory.0.join("wide.png");
        image::RgbaImage::from_fn(2048, 32, |x, y| {
            image::Rgba([(x % 255) as u8, y as u8, 120, 255])
        })
        .save(&path)
        .unwrap();
        let original = std::fs::read(&path).unwrap();
        let id = tasks.submit_load(path.clone()).unwrap();
        let TaskResult::Loaded(source) = wait_image(&tasks, id) else {
            panic!("expected source")
        };
        tasks.forget(id);
        for (preset, dimensions, edge) in [
            (ImagePreset::Archive, (2048, 32), None),
            (ImagePreset::Share, (1920, 30), Some(1920)),
            (ImagePreset::Web, (1280, 20), Some(1280)),
        ] {
            let request = image_request(source.clone(), preset);
            assert_eq!(request.jpeg_quality, 80, "the approved JPEG quality is 80");
            assert_eq!(request.max_edge, edge);
            let result = process_image(&tasks, request, &AtomicBool::new(false)).unwrap();
            let decoded = image::open(result.output_file.unwrap()).unwrap().to_rgba8();
            assert_eq!(decoded.dimensions(), dimensions);
        }
        assert_eq!(std::fs::read(path).unwrap(), original);
    }

    #[test]
    fn assistant_image_execution_keeps_the_selected_redactions() {
        let directory = TestDir::new();
        let tasks = ImageTasks::with_output_dir(directory.0.join("results"));
        let source = selected_image(&tasks, &directory);
        let original = std::fs::read(&source.source_path).unwrap();
        let context = ExecutionContext {
            selected_image: Some(source.clone()),
            selected_redactions: vec![crate::image_tasks::Redaction {
                x: 5,
                y: 5,
                width: 10,
                height: 10,
            }],
            ..Default::default()
        };
        let result = execute(
            &ToolAction::ProcessImage {
                preset: ImagePreset::Archive,
            },
            &context,
            &AtomicBool::new(false),
            &mut Some(tasks),
            &mut None,
        )
        .unwrap();
        let output = image::open(result.output_file.unwrap())
            .unwrap()
            .into_rgba8();
        assert_eq!(output.get_pixel(8, 8).0, [0, 0, 0, 255]);
        assert_eq!(output.get_pixel(20, 20).0, [10, 80, 160, 255]);
        assert_eq!(std::fs::read(&source.source_path).unwrap(), original);
    }

    #[test]
    fn assistant_pre_cancelled_image_does_not_queue_or_publish() {
        let directory = TestDir::new();
        let output_dir = directory.0.join("results");
        let tasks = ImageTasks::with_output_dir(output_dir.clone());
        let source = selected_image(&tasks, &directory);
        let result = process_image(
            &tasks,
            image_request(source, ImagePreset::Archive),
            &AtomicBool::new(true),
        );
        assert!(result.unwrap_err().contains("已取消"));
        assert!(!tasks.has_pending());
        assert!(!output_dir.exists());
    }

    #[cfg(not(windows))]
    #[test]
    fn assistant_system_tools_report_unsupported_with_correlated_completion() {
        let mut executor = Executor::new(egui::Context::default());
        assert!(!executor.is_busy());
        assert!(
            executor.sender.is_none(),
            "planning must not start a worker"
        );
        let dispatch = StepDispatch {
            revision: PlanRevision(42),
            index: 3,
            action: ToolAction::ReadStatus,
        };
        executor
            .submit(dispatch.clone(), ExecutionContext::default())
            .unwrap();
        assert!(executor.is_busy());
        executor.cancel();
        assert!(
            executor.is_busy(),
            "cancel waits for the real completion receipt"
        );
        assert!(executor
            .submit(dispatch.clone(), ExecutionContext::default())
            .is_err());
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(event) = executor.poll().pop() {
                assert_eq!(event.dispatch, dispatch);
                let error = event.result.unwrap_err();
                assert!(error.contains("Windows") || error.contains("已取消"));
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!executor.is_busy());
        assert!(read_status_checked().unwrap_err().contains("Windows"));
        for action in [
            ToolAction::SetVolume { percent: 30 },
            ToolAction::SetMute { muted: true },
            ToolAction::OpenTarget {
                target_id: "calculator".into(),
            },
        ] {
            assert!(execute(
                &action,
                &ExecutionContext::default(),
                &AtomicBool::new(false),
                &mut None,
                &mut None
            )
            .unwrap_err()
            .contains("Windows"));
        }
    }
}
