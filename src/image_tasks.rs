//! Local image work runs on one bounded worker. The UI owns textures, never decoders.
//!
//! Rectangle coordinates refer to the decoded, EXIF-orientation-normalized pixels. PNG and WebP
//! use lossless encoders; JPEG uses the requested quality and a white alpha background.
//! Cancelling an encoder is cooperative: a running task stays running until the
//! encoder has returned and its unpublished output has been removed.

use image::{ImageDecoder, ImageEncoder, RgbaImage};
use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, BufWriter, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_INPUT_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_PIXELS: u64 = 24_000_000;
pub const MAX_LIVE_PIXEL_BYTES: u64 = 256 * 1024 * 1024;
const MAX_DIMENSION: u32 = 16_384;
const MAX_DECODE_ALLOC_BYTES: u64 = 128 * 1024 * 1024;
const PREVIEW_EDGE: u32 = 640;
const QUEUE_CAPACITY: usize = 8;
// Loads are temporary editor work; they must not consume the processing history
// shown by the UI. Each kind has its own bounded history.
const HISTORY_CAPACITY: usize = 24;
// The UI adds the accepted job before trimming its 24 rows and forgetting the
// removed record. Keep that handoff from evicting an unseen terminal snapshot.
const PROCESS_HISTORY_CAPACITY: usize = HISTORY_CAPACITY + 1;
const MAX_REDACTIONS: usize = 256;
static NEXT_TASK_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_FILE_ID: AtomicU64 = AtomicU64::new(1);

pub type TaskId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    Png,
    Jpeg,
    WebP,
}

impl OutputFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::WebP => "webp",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::WebP => "WebP",
        }
    }

    fn from_image_format(format: image::ImageFormat) -> Result<Self, String> {
        match format {
            image::ImageFormat::Png => Ok(Self::Png),
            image::ImageFormat::Jpeg => Ok(Self::Jpeg),
            image::ImageFormat::WebP => Ok(Self::WebP),
            _ => Err("仅支持 PNG、JPEG 和 WebP 图片".to_owned()),
        }
    }
}

/// An opaque black rectangle in orientation-normalized source pixels, with an exclusive end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Redaction {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Redaction {
    fn clipped(self, width: u32, height: u32) -> Self {
        let x = self.x.min(width);
        let y = self.y.min(height);
        Self {
            x,
            y,
            width: self.x.saturating_add(self.width).min(width) - x,
            height: self.y.saturating_add(self.height).min(height) - y,
        }
    }

    fn scaled(self, original: (u32, u32), output: (u32, u32)) -> Self {
        let clipped = self.clipped(original.0, original.1);
        if clipped.width == 0 || clipped.height == 0 {
            return Self {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            };
        }
        let x = u64::from(clipped.x) * u64::from(output.0) / u64::from(original.0);
        let y = u64::from(clipped.y) * u64::from(output.1) / u64::from(original.1);
        let end_x = (u64::from(clipped.x + clipped.width) * u64::from(output.0))
            .div_ceil(u64::from(original.0));
        let end_y = (u64::from(clipped.y + clipped.height) * u64::from(output.1))
            .div_ceil(u64::from(original.1));
        Self {
            x: x as u32,
            y: y as u32,
            width: (end_x - x) as u32,
            height: (end_y - y) as u32,
        }
    }
}

pub struct LoadedImage {
    pub source_path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub source_size: u64,
    pub format: OutputFormat,
    pub preview: Arc<RgbaImage>,
    pixels: RgbaImage,
}

impl std::fmt::Debug for LoadedImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedImage")
            .field("source_path", &self.source_path)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("source_size", &self.source_size)
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub struct OutputImage {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub format: OutputFormat,
    pub size: u64,
    /// Decoded from the completed output, so JPEG artefacts are visible here too.
    pub preview: Arc<RgbaImage>,
}

impl std::fmt::Debug for OutputImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OutputImage")
            .field("path", &self.path)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("format", &self.format)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug)]
pub struct ProcessRequest {
    pub source: Arc<LoadedImage>,
    pub redactions: Vec<Redaction>,
    pub format: OutputFormat,
    pub jpeg_quality: u8,
    /// Only reduces size. None preserves original dimensions.
    pub max_edge: Option<u32>,
}

#[derive(Clone, Debug)]
pub enum TaskResult {
    Loaded(Arc<LoadedImage>),
    Processed(OutputImage),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Reading,
    Decoding,
    Preview,
    Redacting,
    Resizing,
    Encoding,
    Saving,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Reading => "正在读取图片",
            Self::Decoding => "正在解码图片",
            Self::Preview => "正在生成预览",
            Self::Redacting => "正在实心打码",
            Self::Resizing => "正在调整尺寸",
            Self::Encoding => "正在编码图片",
            Self::Saving => "正在保存副本",
        }
    }
}

#[derive(Clone, Debug)]
pub enum TaskStatus {
    Queued,
    Running { stage: Stage, progress: Option<f32> },
    Success(TaskResult),
    Failed(String),
    Cancelled,
}

impl TaskStatus {
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Success(_) | Self::Failed(_) | Self::Cancelled)
    }
}

#[derive(Clone, Debug)]
pub struct TaskSnapshot {
    pub id: TaskId,
    pub status: TaskStatus,
    pub cancel_requested: bool,
}

#[derive(Clone)]
enum Work {
    Load(PathBuf),
    Process(ProcessRequest),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TaskKind {
    Load,
    Process,
}

impl Work {
    fn kind(&self) -> TaskKind {
        match self {
            Self::Load(_) => TaskKind::Load,
            Self::Process(_) => TaskKind::Process,
        }
    }
}

struct Record {
    // Successful processing releases its request, but still occupies its own
    // history kind until the corresponding UI row is removed.
    kind: TaskKind,
    request: Option<Work>,
    status: TaskStatus,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
struct State {
    records: BTreeMap<TaskId, Record>,
    order: VecDeque<TaskId>,
}

struct QueuedWork {
    id: TaskId,
    request: Work,
    cancel: Arc<AtomicBool>,
}

/// Dropping this handle signals cancellation without joining the worker on the UI.
pub struct ImageTasks {
    sender: Option<mpsc::SyncSender<QueuedWork>>,
    state: Arc<Mutex<State>>,
    startup_error: Option<String>,
}

impl Default for ImageTasks {
    fn default() -> Self {
        Self::new()
    }
}

impl ImageTasks {
    pub fn new() -> Self {
        Self::with_output_dir(crate::model::config_dir().join("image-results"))
    }

    pub(crate) fn with_output_dir(output_dir: PathBuf) -> Self {
        let (sender, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);
        let state = Arc::new(Mutex::new(State::default()));
        let worker_state = state.clone();
        let worker = std::thread::Builder::new()
            .name("image-tasks".to_owned())
            .spawn(move || worker_loop(receiver, worker_state, output_dir));
        match worker {
            Ok(_) => Self {
                sender: Some(sender),
                state,
                startup_error: None,
            },
            Err(error) => Self {
                sender: None,
                state,
                startup_error: Some(format!("图片处理线程无法启动：{error}")),
            },
        }
    }

    pub fn submit_load(&self, path: PathBuf) -> Result<TaskId, String> {
        self.submit(Work::Load(path))
    }

    pub fn submit_process(&self, request: ProcessRequest) -> Result<TaskId, String> {
        validate_request(&request)?;
        self.submit(Work::Process(request))
    }

    fn submit(&self, request: Work) -> Result<TaskId, String> {
        let Some(sender) = &self.sender else {
            return Err(self
                .startup_error
                .clone()
                .unwrap_or_else(|| "图片处理线程已停止".to_owned()));
        };
        let id = NEXT_TASK_ID.fetch_add(1, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let kind = request.kind();
        let history_capacity = match kind {
            TaskKind::Load => HISTORY_CAPACITY,
            TaskKind::Process => PROCESS_HISTORY_CAPACITY,
        };
        let evict = if state
            .records
            .values()
            .filter(|record| record.kind == kind)
            .count()
            >= history_capacity
        {
            let Some(old_id) = state.order.iter().find(|id| {
                state
                    .records
                    .get(*id)
                    .is_some_and(|record| record.kind == kind && record.status.is_terminal())
            }) else {
                return Err("图片任务过多，请等待当前任务完成".to_owned());
            };
            Some(*old_id)
        } else {
            None
        };
        // Keep the lock through enqueue and registration: a worker can receive
        // this job now, but cannot publish a stage until its record exists.
        // Rejected submissions leave all previous retry requests untouched.
        sender
            .try_send(QueuedWork {
                id,
                request: request.clone(),
                cancel: cancel.clone(),
            })
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => "图片处理队列已满，请稍后再试".to_owned(),
                mpsc::TrySendError::Disconnected(_) => {
                    "图片处理线程已停止，请重新打开图片工具".to_owned()
                }
            })?;
        if let Some(old_id) = evict {
            state.records.remove(&old_id);
            state.order.retain(|id| *id != old_id);
        }
        state.records.insert(
            id,
            Record {
                kind,
                request: Some(request),
                status: TaskStatus::Queued,
                cancel,
            },
        );
        state.order.push_back(id);
        Ok(id)
    }

    pub fn snapshot(&self, id: TaskId) -> Option<TaskSnapshot> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.records.get(&id).map(|record| TaskSnapshot {
            id,
            status: record.status.clone(),
            cancel_requested: record.cancel.load(Ordering::Acquire),
        })
    }

    pub fn cancel(&self, id: TaskId) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let Some(record) = state.records.get_mut(&id) else {
            return false;
        };
        if record.status.is_terminal() {
            return false;
        }
        record.cancel.store(true, Ordering::Release);
        if matches!(record.status, TaskStatus::Queued) {
            record.status = TaskStatus::Cancelled;
        }
        true
    }

    /// Retrying creates a new identity; late snapshots never belong to the new job.
    pub fn retry(&self, id: TaskId) -> Result<TaskId, String> {
        let request = {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let record = state
                .records
                .get(&id)
                .ok_or_else(|| "任务已过期，请重新选择图片".to_owned())?;
            if !record.status.is_terminal() {
                return Err("请等待任务结束后再重试".to_owned());
            }
            record
                .request
                .clone()
                .ok_or_else(|| "任务已完成，请用当前图片重新处理".to_owned())?
        };
        self.submit(request)
    }

    /// Forget completed loads once the editor holds its Arc, releasing history memory.
    pub fn forget(&self, id: TaskId) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if !state
            .records
            .get(&id)
            .is_some_and(|record| record.status.is_terminal())
        {
            return false;
        }
        state.records.remove(&id);
        state.order.retain(|old_id| *old_id != id);
        true
    }

    pub fn has_pending(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state
            .records
            .values()
            .any(|record| !record.status.is_terminal())
    }
}

impl Drop for ImageTasks {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        for record in state.records.values_mut() {
            if !record.status.is_terminal() {
                record.cancel.store(true, Ordering::Release);
            }
        }
        self.sender.take();
    }
}

struct WorkerContext<'a> {
    id: TaskId,
    state: &'a Mutex<State>,
    cancel: &'a AtomicBool,
}

impl WorkerContext<'_> {
    fn check_cancel(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::Acquire) {
            Err("任务已取消".to_owned())
        } else {
            Ok(())
        }
    }

    fn stage(&self, stage: Stage, progress: Option<f32>) -> Result<(), String> {
        self.check_cancel()?;
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        self.check_cancel()?;
        if let Some(record) = state.records.get_mut(&self.id) {
            record.status = TaskStatus::Running { stage, progress };
        }
        Ok(())
    }
}

struct Completed {
    result: TaskResult,
    pending: Option<PendingOutput>,
}

fn worker_loop(
    receiver: mpsc::Receiver<QueuedWork>,
    state: Arc<Mutex<State>>,
    output_dir: PathBuf,
) {
    let mut originals: Vec<Weak<LoadedImage>> = Vec::new();
    while let Ok(job) = receiver.recv() {
        let context = WorkerContext {
            id: job.id,
            state: &state,
            cancel: &job.cancel,
        };
        if context.check_cancel().is_err() {
            continue;
        }
        let outcome =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &job.request {
                Work::Load(path) => {
                    load_image(path, &context, &mut originals).map(|loaded| Completed {
                        result: TaskResult::Loaded(loaded),
                        pending: None,
                    })
                }
                Work::Process(request) => process_image(request, &output_dir, &context),
            }))
            .unwrap_or_else(|_| Err("图片处理意外中止，请重试".to_owned()));
        let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
        let Some(record) = state.records.get_mut(&job.id) else {
            continue;
        };
        // Hold the state lock through publication. Cancellation either wins here,
        // causing the pending guard to remove the file, or sees completed success.
        if job.cancel.load(Ordering::Acquire) {
            drop(outcome);
            record.status = TaskStatus::Cancelled;
        } else {
            record.status = match outcome {
                Ok(mut completed) => {
                    if let Some(pending) = completed.pending.as_mut() {
                        pending.committed = true;
                    }
                    // Successful outputs retain only their small preview. Keeping
                    // their retry request would pin every old full-size original.
                    if matches!(completed.result, TaskResult::Processed(_)) {
                        record.request = None;
                    }
                    TaskStatus::Success(completed.result)
                }
                Err(error) => TaskStatus::Failed(error),
            };
        }
    }
}

fn dimensions_allowed(width: u32, height: u32) -> Result<(), String> {
    if width == 0
        || height == 0
        || width > MAX_DIMENSION
        || height > MAX_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        return Err("图片尺寸超出限制：最多 2400 万像素，单边不超过 16384 像素".to_owned());
    }
    Ok(())
}

fn decoder_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);
    limits
}

fn reader_for(bytes: &[u8]) -> Result<image::ImageReader<Cursor<&[u8]>>, String> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| format!("无法识别图片格式：{error}"))?;
    let format = reader
        .format()
        .ok_or_else(|| "无法识别图片格式".to_owned())?;
    OutputFormat::from_image_format(format)?;
    reader.limits(decoder_limits());
    Ok(reader)
}

fn load_image(
    path: &Path,
    context: &WorkerContext<'_>,
    originals: &mut Vec<Weak<LoadedImage>>,
) -> Result<Arc<LoadedImage>, String> {
    context.stage(Stage::Reading, None)?;
    let mut file = File::open(path).map_err(|error| format!("无法打开图片：{error}"))?;
    let metadata = file
        .metadata()
        .map_err(|error| format!("无法读取图片信息：{error}"))?;
    if !metadata.is_file() {
        return Err("请选择本地图片文件".to_owned());
    }
    if metadata.len() > MAX_INPUT_BYTES {
        return Err("图片文件超过 64 MiB 限制".to_owned());
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    let mut block = [0_u8; 64 * 1024];
    loop {
        context.check_cancel()?;
        let read = file
            .read(&mut block)
            .map_err(|error| format!("无法读取图片：{error}"))?;
        if read == 0 {
            break;
        }
        if bytes.len() as u64 + read as u64 > MAX_INPUT_BYTES {
            return Err("图片文件超过 64 MiB 限制".to_owned());
        }
        bytes.extend_from_slice(&block[..read]);
        let progress =
            (metadata.len() > 0).then(|| (bytes.len() as f32 / metadata.len() as f32).min(1.0));
        context.stage(Stage::Reading, progress)?;
    }
    context.stage(Stage::Decoding, None)?;
    let reader = reader_for(&bytes)?;
    let format = OutputFormat::from_image_format(reader.format().unwrap())?;
    let (width, height) = reader
        .into_dimensions()
        .map_err(|error| format!("无法读取图片尺寸：{error}"))?;
    dimensions_allowed(width, height)?;
    release_old_loaded_history(context.state, context.id);
    originals.retain(|source| source.strong_count() > 0);
    let live_bytes: u64 = originals
        .iter()
        .filter_map(Weak::upgrade)
        .map(|source| u64::from(source.width) * u64::from(source.height) * 4)
        .sum();
    check_live_budget(live_bytes, width, height)?;
    context.check_cancel()?;
    let mut decoder = reader_for(&bytes)?
        .into_decoder()
        .map_err(|error| format!("图片解码失败或超出内存限制：{error}"))?;
    // ImageReader::decode reserves the decoded buffer itself. Calling
    // into_decoder for EXIF must retain that allocation check explicitly.
    let mut limits = decoder_limits();
    limits
        .reserve(decoder.total_bytes())
        .map_err(|error| format!("图片解码超出内存限制：{error}"))?;
    decoder
        .set_limits(limits)
        .map_err(|error| format!("图片解码超出内存限制：{error}"))?;
    let orientation = decoder
        .orientation()
        .map_err(|error| format!("无法读取图片方向：{error}"))?;
    let mut decoded = image::DynamicImage::from_decoder(decoder)
        .map_err(|error| format!("图片解码失败或超出内存限制：{error}"))?;
    context.check_cancel()?;
    decoded.apply_orientation(orientation);
    let pixels = decoded.into_rgba8();
    // Orientation can swap the axes. All public dimensions, previews and masks
    // use the normalized pixels, never the pre-rotation JPEG header dimensions.
    let (width, height) = pixels.dimensions();
    context.stage(Stage::Preview, None)?;
    let preview = Arc::new(make_preview(&pixels));
    context.check_cancel()?;
    let loaded = Arc::new(LoadedImage {
        source_path: path.to_owned(),
        width,
        height,
        source_size: bytes.len() as u64,
        format,
        preview,
        pixels,
    });
    originals.push(Arc::downgrade(&loaded));
    Ok(loaded)
}

fn release_old_loaded_history(state: &Mutex<State>, current_id: TaskId) {
    let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
    let ids: Vec<_> = state
        .records
        .iter()
        .filter_map(|(id, record)| {
            (*id != current_id
                && matches!(record.status, TaskStatus::Success(TaskResult::Loaded(_))))
            .then_some(*id)
        })
        .collect();
    for id in ids {
        state.records.remove(&id);
        state.order.retain(|old| *old != id);
    }
}

fn make_preview(pixels: &RgbaImage) -> RgbaImage {
    if pixels.width() <= PREVIEW_EDGE && pixels.height() <= PREVIEW_EDGE {
        pixels.clone()
    } else {
        let (width, height) = fit_dimensions(pixels.width(), pixels.height(), PREVIEW_EDGE);
        image::imageops::thumbnail(pixels, width, height)
    }
}

pub(crate) fn fit_dimensions(width: u32, height: u32, max_edge: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= max_edge {
        return (width, height);
    }
    let scaled = |dimension: u32| {
        (u64::from(dimension) * u64::from(max_edge) / u64::from(longest)).max(1) as u32
    };
    (scaled(width), scaled(height))
}

fn check_live_budget(live_bytes: u64, width: u32, height: u32) -> Result<(), String> {
    if live_bytes.saturating_add(u64::from(width) * u64::from(height) * 4) > MAX_LIVE_PIXEL_BYTES {
        Err("已打开图片的像素内存超过 256 MiB，请关闭旧图片并等待任务结束后重试".to_owned())
    } else {
        Ok(())
    }
}

fn validate_request(request: &ProcessRequest) -> Result<(), String> {
    dimensions_allowed(request.source.width, request.source.height)?;
    if request.redactions.len() > MAX_REDACTIONS {
        return Err("打码框最多 256 个".to_owned());
    }
    if !(1..=100).contains(&request.jpeg_quality) {
        return Err("JPEG 质量应为 1 至 100".to_owned());
    }
    if request
        .max_edge
        .is_some_and(|edge| edge == 0 || edge > MAX_DIMENSION)
    {
        return Err("最长边应为 1 至 16384 像素".to_owned());
    }
    Ok(())
}

fn apply_redactions(
    pixels: &mut RgbaImage,
    redactions: &[Redaction],
    context: &WorkerContext<'_>,
) -> Result<(), String> {
    let rectangles: Vec<_> = redactions
        .iter()
        .map(|rect| rect.clipped(pixels.width(), pixels.height()))
        .collect();
    let total_rows: u64 = rectangles.iter().map(|rect| u64::from(rect.height)).sum();
    let mut completed_rows = 0_u64;
    context.stage(Stage::Redacting, (total_rows > 0).then_some(0.0))?;
    let stride = pixels.width() as usize * 4;
    for rect in rectangles {
        for y in rect.y..rect.y + rect.height {
            if completed_rows % 64 == 0 {
                context.check_cancel()?;
                context.stage(
                    Stage::Redacting,
                    Some(completed_rows as f32 / total_rows as f32),
                )?;
            }
            let start = y as usize * stride + rect.x as usize * 4;
            let end = start + rect.width as usize * 4;
            for rgba in pixels.as_mut()[start..end].chunks_exact_mut(4) {
                rgba.copy_from_slice(&[0, 0, 0, 255]);
            }
            completed_rows += 1;
        }
    }
    context.check_cancel()
}

fn process_image(
    request: &ProcessRequest,
    output_dir: &Path,
    context: &WorkerContext<'_>,
) -> Result<Completed, String> {
    validate_request(request)?;
    context.stage(Stage::Redacting, None)?;
    let mut pixels = request.source.pixels.clone();
    apply_redactions(&mut pixels, &request.redactions, context)?;
    if let Some(max_edge) = request
        .max_edge
        .filter(|edge| *edge < pixels.width().max(pixels.height()))
    {
        context.stage(Stage::Resizing, None)?;
        let (width, height) = fit_dimensions(pixels.width(), pixels.height(), max_edge);
        pixels = image::imageops::thumbnail(&pixels, width, height);
        // Round outward and reapply after resampling: final masked pixels stay
        // opaque instead of receiving colour from neighbouring sensitive pixels.
        let scaled: Vec<_> = request
            .redactions
            .iter()
            .map(|rect| {
                rect.scaled(
                    (request.source.width, request.source.height),
                    pixels.dimensions(),
                )
            })
            .collect();
        apply_redactions(&mut pixels, &scaled, context)?;
    }
    context.stage(Stage::Saving, None)?;
    fs::create_dir_all(output_dir).map_err(|error| format!("无法创建图片结果目录：{error}"))?;
    let (mut pending, mut file) =
        create_output(output_dir, &request.source.source_path, request.format)?;
    context.stage(Stage::Encoding, None)?;
    encode_image(
        &pixels,
        request.format,
        request.jpeg_quality,
        &mut file,
        context.cancel,
    )?;
    context.stage(Stage::Saving, None)?;
    file.sync_all()
        .map_err(|error| format!("图片副本保存失败：{error}"))?;
    let size = file
        .metadata()
        .map_err(|error| format!("无法读取图片结果：{error}"))?
        .len();
    let (width, height) = pixels.dimensions();
    drop(file);
    drop(pixels);
    context.stage(Stage::Preview, None)?;
    let mut reader = image::ImageReader::new(BufReader::new(
        File::open(&pending.path).map_err(|error| format!("无法预览处理结果：{error}"))?,
    ))
    .with_guessed_format()
    .map_err(|error| format!("无法预览处理结果：{error}"))?;
    reader.limits(decoder_limits());
    let decoded = reader
        .decode()
        .map_err(|error| format!("处理结果验证失败：{error}"))?
        .into_rgba8();
    if decoded.dimensions() != (width, height) {
        return Err("处理结果尺寸校验失败".to_owned());
    }
    let preview = Arc::new(make_preview(&decoded));
    context.stage(Stage::Saving, None)?;
    // A final extension appears only after the whole encoded file has been
    // synced and decoded successfully. An interrupted process leaves only .part.
    pending.publish()?;
    context.check_cancel()?;
    let output = OutputImage {
        path: pending.destination.clone(),
        width,
        height,
        format: request.format,
        size,
        preview,
    };
    Ok(Completed {
        result: TaskResult::Processed(output),
        pending: Some(pending),
    })
}

struct CancelWriter<'a, W> {
    inner: W,
    cancel: &'a AtomicBool,
}

impl<W: Write> Write for CancelWriter<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(std::io::Error::other("image task cancelled"));
        }
        self.inner.write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(std::io::Error::other("image task cancelled"));
        }
        self.inner.flush()
    }
}

fn encode_image(
    pixels: &RgbaImage,
    format: OutputFormat,
    quality: u8,
    file: &mut File,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut writer = BufWriter::new(CancelWriter {
        inner: file,
        cancel,
    });
    let (width, height) = pixels.dimensions();
    let encoded = match format {
        OutputFormat::Png => image::codecs::png::PngEncoder::new_with_quality(
            &mut writer,
            image::codecs::png::CompressionType::Best,
            image::codecs::png::FilterType::Adaptive,
        )
        .write_image(
            pixels.as_raw(),
            width,
            height,
            image::ExtendedColorType::Rgba8,
        ),
        OutputFormat::WebP => image::codecs::webp::WebPEncoder::new_lossless(&mut writer)
            .write_image(
                pixels.as_raw(),
                width,
                height,
                image::ExtendedColorType::Rgba8,
            ),
        OutputFormat::Jpeg => {
            let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
            for (index, rgba) in pixels.as_raw().chunks_exact(4).enumerate() {
                if index % 16_384 == 0 && cancel.load(Ordering::Acquire) {
                    return Err("任务已取消".to_owned());
                }
                let alpha = u32::from(rgba[3]);
                for component in &rgba[..3] {
                    rgb.push(
                        ((u32::from(*component) * alpha + 255 * (255 - alpha) + 127) / 255) as u8,
                    );
                }
            }
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, quality).encode(
                &rgb,
                width,
                height,
                image::ExtendedColorType::Rgb8,
            )
        }
    };
    encoded.map_err(|error| format!("图片编码失败：{error}"))?;
    writer
        .flush()
        .map_err(|error| format!("图片副本写入失败：{error}"))
}

struct PendingOutput {
    /// Unique unpublished file. It is deliberately not named as an image result.
    path: PathBuf,
    destination: PathBuf,
    published: bool,
    committed: bool,
}

impl PendingOutput {
    fn publish(&mut self) -> Result<(), String> {
        // Creating a hard link is an atomic, no-clobber publication on the same
        // filesystem. Unlike rename(), it can never replace an existing file.
        fs::hard_link(&self.path, &self.destination).map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                "图片结果文件名已被占用，请重试；原有文件未改动".to_owned()
            } else {
                format!("无法安全保存图片结果，请使用支持同目录硬链接的本机结果目录：{error}")
            }
        })?;
        self.published = true;
        fs::remove_file(&self.path).map_err(|error| format!("无法清理图片临时文件：{error}"))?;
        Ok(())
    }
}

impl Drop for PendingOutput {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        if self.published && !self.committed {
            let _ = fs::remove_file(&self.destination);
        }
    }
}

fn create_output(
    directory: &Path,
    source: &Path,
    format: OutputFormat,
) -> Result<(PendingOutput, File), String> {
    let stem = source
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("image");
    let stem: String = stem
        .chars()
        .take(40)
        .map(|character| {
            if character.is_control()
                || matches!(
                    character,
                    '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
                )
            {
                '_'
            } else {
                character
            }
        })
        .collect();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    for _ in 0..32 {
        let sequence = NEXT_FILE_ID.fetch_add(1, Ordering::Relaxed);
        let destination = directory.join(format!(
            "{stem}-处理结果-{stamp}-{sequence}.{}",
            format.extension()
        ));
        let path = directory.join(format!(".daozai-image-{stamp}-{sequence}.part"));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => {
                return Ok((
                    PendingOutput {
                        path,
                        destination,
                        published: false,
                        committed: false,
                    },
                    file,
                ))
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("无法创建图片副本：{error}")),
        }
    }
    Err("无法为处理结果分配唯一文件名，请重试".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            let sequence = NEXT_FILE_ID.fetch_add(1, Ordering::Relaxed);
            let directory = std::env::temp_dir().join(format!(
                "daozai-image-task-test-{}-{sequence}",
                std::process::id()
            ));
            fs::create_dir_all(&directory).unwrap();
            Self(directory)
        }
        fn join(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn wait_for(tasks: &ImageTasks, id: TaskId) -> TaskStatus {
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            let snapshot = tasks
                .snapshot(id)
                .expect("the requested task must remain in history");
            if snapshot.status.is_terminal() {
                return snapshot.status;
            }
            assert!(Instant::now() < until, "image task timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn loaded_from(tasks: &ImageTasks, path: &Path) -> Arc<LoadedImage> {
        let id = tasks.submit_load(path.to_owned()).unwrap();
        match wait_for(tasks, id) {
            TaskStatus::Success(TaskResult::Loaded(source)) => {
                assert!(tasks.forget(id));
                source
            }
            status => panic!("expected loaded image, got {status:?}"),
        }
    }

    fn output_from(tasks: &ImageTasks, request: ProcessRequest) -> OutputImage {
        let id = tasks.submit_process(request).unwrap();
        match wait_for(tasks, id) {
            TaskStatus::Success(TaskResult::Processed(output)) => output,
            status => panic!("expected processed image, got {status:?}"),
        }
    }

    fn request(source: Arc<LoadedImage>, format: OutputFormat) -> ProcessRequest {
        ProcessRequest {
            source,
            redactions: Vec::new(),
            format,
            jpeg_quality: 93,
            max_edge: None,
        }
    }

    fn jpeg_with_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
        assert_eq!(&jpeg[..2], &[0xff, 0xd8]);
        // APP1: Exif signature + little-endian TIFF header + one SHORT IFD entry.
        let mut exif = b"Exif\0\0II".to_vec();
        exif.extend_from_slice(&42_u16.to_le_bytes());
        exif.extend_from_slice(&8_u32.to_le_bytes());
        exif.extend_from_slice(&1_u16.to_le_bytes());
        exif.extend_from_slice(&0x0112_u16.to_le_bytes());
        exif.extend_from_slice(&3_u16.to_le_bytes());
        exif.extend_from_slice(&1_u32.to_le_bytes());
        exif.extend_from_slice(&orientation.to_le_bytes());
        exif.extend_from_slice(&0_u16.to_le_bytes());
        exif.extend_from_slice(&0_u32.to_le_bytes());
        let mut fixture = jpeg[..2].to_vec();
        fixture.extend_from_slice(&[0xff, 0xe1]);
        fixture.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        fixture.extend_from_slice(&exif);
        fixture.extend_from_slice(&jpeg[2..]);
        fixture
    }

    #[test]
    fn image_tasks_jpeg_exif_orientation_normalizes_preview_dimensions_and_masks() {
        let directory = TestDir::new();
        let tasks = ImageTasks::with_output_dir(directory.join("results"));
        let source = image::RgbImage::from_fn(48, 32, |x, y| {
            image::Rgb(match (x < 24, y < 16) {
                (true, true) => [240, 10, 10],
                (false, true) => [10, 240, 10],
                (true, false) => [10, 10, 240],
                (false, false) => [240, 240, 10],
            })
        });
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 98)
            .encode(source.as_raw(), 48, 32, image::ExtendedColorType::Rgb8)
            .unwrap();
        let raw_decoded = image::load_from_memory(&jpeg).unwrap().into_rgba8();
        for orientation in [6_u16, 8_u16] {
            let fixture = jpeg_with_orientation(&jpeg, orientation);
            let path = directory.join(&format!("phone-orientation-{orientation}.jpg"));
            fs::write(&path, &fixture).unwrap();
            let loaded = loaded_from(&tasks, &path);
            let expected = if orientation == 6 {
                image::imageops::rotate90(&raw_decoded)
            } else {
                image::imageops::rotate270(&raw_decoded)
            };
            assert_eq!((loaded.width, loaded.height), (32, 48));
            assert_eq!(loaded.pixels, expected);
            assert_eq!(*loaded.preview, expected);
            let red_position = if orientation == 6 { (23, 8) } else { (8, 39) };
            let red = loaded.preview.get_pixel(red_position.0, red_position.1).0;
            assert!(red[0] > 200 && red[1] < 50 && red[2] < 50);
            let mut job = request(loaded, OutputFormat::Png);
            job.redactions.push(Redaction {
                x: 2,
                y: 3,
                width: 10,
                height: 12,
            });
            let output = output_from(&tasks, job);
            let decoded = image::open(output.path).unwrap().into_rgba8();
            assert_eq!(decoded.dimensions(), (32, 48));
            assert_eq!(decoded.get_pixel(3, 4).0, [0, 0, 0, 255]);
            assert_eq!(decoded.get_pixel(20, 35), expected.get_pixel(20, 35));
            assert_eq!(fs::read(path).unwrap(), fixture);
        }
    }

    #[test]
    fn image_tasks_three_real_encoders_preserve_original_and_return_actual_preview() {
        let directory = TestDir::new();
        let source_path = directory.join("原始图片.png");
        let mut original = RgbaImage::from_pixel(32, 24, image::Rgba([200, 50, 75, 255]));
        original.put_pixel(0, 0, image::Rgba([0, 80, 240, 0]));
        original.save(&source_path).unwrap();
        let original_bytes = fs::read(&source_path).unwrap();
        let tasks = ImageTasks::with_output_dir(directory.join("results"));
        let source = loaded_from(&tasks, &source_path);
        assert_eq!((source.width, source.height), (32, 24));
        assert_eq!(*source.preview, original);
        let mut paths = Vec::new();
        for format in [OutputFormat::Png, OutputFormat::Jpeg, OutputFormat::WebP] {
            let mut job = request(source.clone(), format);
            job.redactions.push(Redaction {
                x: 8,
                y: 6,
                width: 16,
                height: 12,
            });
            let output = output_from(&tasks, job);
            assert_ne!(output.path, source_path);
            assert_eq!(output.path.extension().unwrap(), format.extension());
            assert!(output.size > 0);
            assert_eq!(output.size, fs::metadata(&output.path).unwrap().len());
            let decoded = image::open(&output.path).unwrap().into_rgba8();
            assert_eq!(decoded.dimensions(), (32, 24));
            assert_eq!(*output.preview, decoded);
            assert_eq!(loaded_from(&tasks, &output.path).format, format);
            let masked = decoded.get_pixel(16, 12).0;
            assert_eq!(masked[3], 255);
            if format == OutputFormat::Jpeg {
                assert!(masked[..3].iter().all(|value| *value <= 8));
                assert!(decoded.get_pixel(0, 0).0[..3]
                    .iter()
                    .all(|value| *value > 200));
            } else {
                assert_eq!(masked, [0, 0, 0, 255]);
                assert_eq!(decoded.get_pixel(0, 0).0[3], 0);
            }
            paths.push(output.path);
        }
        let first_copy = fs::read(&paths[0]).unwrap();
        let again = output_from(&tasks, request(source, OutputFormat::Png));
        assert!(!paths.contains(&again.path));
        assert_eq!(fs::read(&paths[0]).unwrap(), first_copy);
        assert_eq!(fs::read(source_path).unwrap(), original_bytes);
    }

    #[test]
    fn image_tasks_jpeg_composites_alpha_over_white() {
        let directory = TestDir::new();
        let tasks = ImageTasks::with_output_dir(directory.join("results"));
        for (alpha, expected) in [(0_u8, 255_u8), (128_u8, 127_u8)] {
            let path = directory.join(&format!("alpha-{alpha}.png"));
            RgbaImage::from_pixel(16, 16, image::Rgba([0, 0, 0, alpha]))
                .save(&path)
                .unwrap();
            let loaded = loaded_from(&tasks, &path);
            let output = output_from(&tasks, request(loaded, OutputFormat::Jpeg));
            let decoded = image::open(output.path).unwrap().into_rgba8();
            assert!(decoded.pixels().all(|pixel| pixel.0[..3]
                .iter()
                .all(|value| value.abs_diff(expected) <= 2)));
            assert!(decoded.pixels().all(|pixel| pixel.0[3] == 255));
        }
    }

    #[test]
    fn image_tasks_downscale_keeps_outward_rounded_mask_opaque_and_mapping_original() {
        let directory = TestDir::new();
        let path = directory.join("transparent.png");
        RgbaImage::from_pixel(8, 4, image::Rgba([200, 80, 40, 0]))
            .save(&path)
            .unwrap();
        let tasks = ImageTasks::with_output_dir(directory.join("results"));
        let source = loaded_from(&tasks, &path);
        let mut job = request(source, OutputFormat::Png);
        job.max_edge = Some(4);
        job.redactions.push(Redaction {
            x: 2,
            y: 1,
            width: 2,
            height: 2,
        });
        job.redactions.push(Redaction {
            x: u32::MAX,
            y: 0,
            width: u32::MAX,
            height: 10,
        });
        let output = output_from(&tasks, job);
        assert_eq!((output.width, output.height), (4, 2));
        let decoded = image::open(output.path).unwrap().into_rgba8();
        assert_eq!(decoded.get_pixel(1, 0).0, [0, 0, 0, 255]);
        assert_eq!(decoded.get_pixel(1, 1).0, [0, 0, 0, 255]);
        assert_eq!(decoded.get_pixel(3, 1).0[3], 0);
    }

    #[test]
    fn image_tasks_preview_is_small_while_edit_coordinates_stay_full_size() {
        let directory = TestDir::new();
        let path = directory.join("wide.png");
        RgbaImage::from_pixel(1280, 800, image::Rgba([20, 60, 80, 255]))
            .save(&path)
            .unwrap();
        let tasks = ImageTasks::with_output_dir(directory.join("results"));
        let loaded = loaded_from(&tasks, &path);
        assert_eq!((loaded.width, loaded.height), (1280, 800));
        assert_eq!(loaded.preview.dimensions(), (640, 400));
        assert_eq!(loaded.pixels.dimensions(), (1280, 800));
    }

    #[test]
    fn image_tasks_enforces_file_pixel_decoder_and_live_memory_limits() {
        assert!(dimensions_allowed(6000, 4000).is_ok());
        assert!(dimensions_allowed(6001, 4000).is_err());
        assert!(dimensions_allowed(MAX_DIMENSION + 1, 1).is_err());
        assert!(dimensions_allowed(0, 10).is_err());
        assert!(check_live_budget(MAX_LIVE_PIXEL_BYTES - 4, 1, 1).is_ok());
        assert!(check_live_budget(MAX_LIVE_PIXEL_BYTES, 1, 1).is_err());
        assert!(check_live_budget(u64::MAX, 1, 1).is_err());
        let directory = TestDir::new();
        let path = directory.join("too-large.png");
        File::create(&path)
            .unwrap()
            .set_len(MAX_INPUT_BYTES + 1)
            .unwrap();
        let tasks = ImageTasks::with_output_dir(directory.join("results"));
        let id = tasks.submit_load(path).unwrap();
        assert!(
            matches!(wait_for(&tasks, id), TaskStatus::Failed(error) if error.contains("64 MiB"))
        );
        let invalid = directory.join("invalid.png");
        fs::write(&invalid, b"not an image").unwrap();
        let id = tasks.submit_load(invalid).unwrap();
        assert!(matches!(wait_for(&tasks, id), TaskStatus::Failed(_)));
        assert!(!directory.join("results").exists());
    }

    #[test]
    fn image_tasks_cancelled_queue_and_failed_retry_get_new_ids() {
        // Start the worker only after cancelling, making queued cancellation
        // deterministic rather than dependent on a race against fast decoding.
        let directory = TestDir::new();
        let path = directory.join("initially-missing.png");
        let state = Arc::new(Mutex::new(State::default()));
        let (sender, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);
        let tasks = ImageTasks {
            sender: Some(sender),
            state: state.clone(),
            startup_error: None,
        };
        let cancelled_id = tasks.submit_load(path.clone()).unwrap();
        assert!(tasks.cancel(cancelled_id));
        assert!(matches!(
            tasks.snapshot(cancelled_id).unwrap().status,
            TaskStatus::Cancelled
        ));
        let worker_output = directory.join("results");
        let handle = std::thread::spawn(move || worker_loop(receiver, state, worker_output));
        let failed_id = tasks.retry(cancelled_id).unwrap();
        assert_ne!(failed_id, cancelled_id);
        assert!(matches!(wait_for(&tasks, failed_id), TaskStatus::Failed(_)));
        RgbaImage::from_pixel(8, 6, image::Rgba([1, 2, 3, 255]))
            .save(path)
            .unwrap();
        let success_id = tasks.retry(failed_id).unwrap();
        assert_ne!(failed_id, success_id);
        assert!(matches!(
            wait_for(&tasks, success_id),
            TaskStatus::Success(TaskResult::Loaded(_))
        ));
        assert!(matches!(
            tasks.snapshot(failed_id).unwrap().status,
            TaskStatus::Failed(_)
        ));
        assert!(tasks.forget(failed_id));
        assert!(tasks.snapshot(failed_id).is_none());
        assert!(tasks.retry(failed_id).is_err());
        drop(tasks);
        handle.join().unwrap();
    }

    #[test]
    fn image_tasks_failed_save_retries_without_overwriting_source() {
        let directory = TestDir::new();
        let path = directory.join("source.png");
        RgbaImage::from_pixel(16, 12, image::Rgba([90, 80, 70, 255]))
            .save(&path)
            .unwrap();
        let original = fs::read(&path).unwrap();
        let blocked_output = directory.join("results");
        fs::write(&blocked_output, b"directory is blocked").unwrap();
        let tasks = ImageTasks::with_output_dir(blocked_output.clone());
        let source = loaded_from(&tasks, &path);
        let failed_id = tasks
            .submit_process(request(source, OutputFormat::Png))
            .unwrap();
        assert!(matches!(wait_for(&tasks, failed_id), TaskStatus::Failed(_)));
        fs::remove_file(&blocked_output).unwrap();
        let retry_id = tasks.retry(failed_id).unwrap();
        assert_ne!(retry_id, failed_id);
        assert!(matches!(
            wait_for(&tasks, retry_id),
            TaskStatus::Success(TaskResult::Processed(_))
        ));
        assert_eq!(fs::read(path).unwrap(), original);
        assert_eq!(fs::read_dir(blocked_output).unwrap().count(), 1);
    }

    #[test]
    fn image_tasks_loads_preserve_visible_process_history_and_retry_trim_handoff() {
        let directory = TestDir::new();
        let path = directory.join("source.png");
        RgbaImage::new(2, 2).save(&path).unwrap();
        let output_dir = directory.join("results");
        fs::write(&output_dir, b"directory is blocked").unwrap();
        let tasks = ImageTasks::with_output_dir(output_dir.clone());
        let source = loaded_from(&tasks, &path);
        let failed_id = tasks
            .submit_process(request(source.clone(), OutputFormat::Png))
            .unwrap();
        assert!(matches!(wait_for(&tasks, failed_id), TaskStatus::Failed(_)));
        fs::remove_file(&output_dir).unwrap();

        let mut visible = vec![failed_id];
        for _ in 1..HISTORY_CAPACITY {
            let id = tasks
                .submit_process(request(source.clone(), OutputFormat::Png))
                .unwrap();
            assert!(matches!(
                wait_for(&tasks, id),
                TaskStatus::Success(TaskResult::Processed(_))
            ));
            visible.push(id);
        }
        // Completed processing has released its request, so history separation
        // must continue to use the persistent kind rather than that request.
        {
            let state = tasks.state.lock().unwrap();
            assert!(visible[1..].iter().all(|id| {
                let record = &state.records[id];
                record.kind == TaskKind::Process && record.request.is_none()
            }));
        }
        let load_id = tasks.submit_load(path).unwrap();
        assert!(matches!(
            wait_for(&tasks, load_id),
            TaskStatus::Success(TaskResult::Loaded(_))
        ));
        assert!(visible.iter().all(|id| tasks.snapshot(*id).is_some()));
        assert!(tasks.forget(load_id));

        let retry_id = tasks.retry(failed_id).unwrap();
        assert_ne!(retry_id, failed_id);
        assert!(matches!(
            wait_for(&tasks, retry_id),
            TaskStatus::Success(TaskResult::Processed(_))
        ));
        // The frontend chooses which row to trim using its last polled states.
        // Keep every snapshot through the 25th accepted submission so that
        // forgetting a different known terminal row cannot strand an old row.
        assert!(visible.iter().all(|id| tasks.snapshot(*id).is_some()));
        assert_eq!(
            tasks.state.lock().unwrap().records.len(),
            PROCESS_HISTORY_CAPACITY
        );
        assert!(tasks.forget(visible[1]));
        assert!(matches!(
            tasks.snapshot(failed_id).unwrap().status,
            TaskStatus::Failed(_)
        ));
        assert!(tasks.snapshot(retry_id).is_some());
        assert_eq!(tasks.state.lock().unwrap().records.len(), HISTORY_CAPACITY);
    }

    #[test]
    fn image_tasks_continuously_cancelled_load_history_remains_bounded() {
        let directory = TestDir::new();
        let state = Arc::new(Mutex::new(State::default()));
        let (sender, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);
        let tasks = ImageTasks {
            sender: Some(sender),
            state,
            startup_error: None,
        };
        let mut ids = Vec::new();
        for _ in 0..HISTORY_CAPACITY * 3 {
            let id = tasks.submit_load(directory.join("replaced.png")).unwrap();
            // Hold the receiver here so cancellation always wins before work
            // starts, then drain the skipped job as worker_loop would do.
            assert!(tasks.cancel(id));
            let queued = receiver.try_recv().unwrap();
            assert_eq!(queued.id, id);
            assert!(queued.cancel.load(Ordering::Acquire));
            assert!(matches!(
                tasks.snapshot(id).unwrap().status,
                TaskStatus::Cancelled
            ));
            ids.push(id);
            let state = tasks.state.lock().unwrap();
            assert!(state.records.len() <= HISTORY_CAPACITY);
            assert_eq!(state.order.len(), state.records.len());
        }
        assert!(tasks.snapshot(ids[0]).is_none());
        assert!(ids[ids.len() - HISTORY_CAPACITY..]
            .iter()
            .all(|id| tasks.snapshot(*id).is_some()));
        assert!(!tasks.has_pending());
    }

    #[test]
    fn image_tasks_full_and_disconnected_submissions_preserve_retry_history() {
        let directory = TestDir::new();
        let path = directory.join("source.png");
        RgbaImage::new(2, 2).save(&path).unwrap();
        let output_dir = directory.join("results");
        fs::write(&output_dir, b"directory is blocked").unwrap();
        let state = Arc::new(Mutex::new(State::default()));
        let (sender, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);
        let mut tasks = ImageTasks {
            sender: Some(sender),
            state: state.clone(),
            startup_error: None,
        };
        let handle = std::thread::spawn(move || worker_loop(receiver, state, output_dir));
        let source = loaded_from(&tasks, &path);
        let mut failed = Vec::new();
        for _ in 0..PROCESS_HISTORY_CAPACITY {
            let id = tasks
                .submit_process(request(source.clone(), OutputFormat::Png))
                .unwrap();
            assert!(matches!(wait_for(&tasks, id), TaskStatus::Failed(_)));
            failed.push(id);
        }
        // Keep the real failed requests, then pause consumption on a fresh
        // channel to exercise queue rejection without encoder timing races.
        drop(tasks.sender.take());
        handle.join().unwrap();
        let (sender, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);
        tasks.sender = Some(sender);
        for _ in 0..QUEUE_CAPACITY {
            tasks
                .submit_process(request(source.clone(), OutputFormat::Png))
                .unwrap();
        }
        let retry_id = failed[QUEUE_CAPACITY];
        let history = tasks.state.lock().unwrap().order.clone();
        assert!(tasks.retry(retry_id).unwrap_err().contains("队列已满"));
        assert_eq!(tasks.state.lock().unwrap().order, history);
        assert!(history.iter().all(|id| tasks.snapshot(*id).is_some()));
        assert!(matches!(
            tasks.snapshot(retry_id).unwrap().status,
            TaskStatus::Failed(_)
        ));

        drop(receiver);
        assert!(tasks.retry(retry_id).unwrap_err().contains("线程已停止"));
        assert_eq!(tasks.state.lock().unwrap().order, history);
        assert!(history.iter().all(|id| tasks.snapshot(*id).is_some()));
        assert!(matches!(
            tasks.snapshot(retry_id).unwrap().status,
            TaskStatus::Failed(_)
        ));
    }

    #[test]
    fn image_tasks_cancelled_encoder_removes_unpublished_copy() {
        let directory = TestDir::new();
        let (pending, mut file) =
            create_output(&directory.0, Path::new("source.png"), OutputFormat::Png).unwrap();
        let pending_path = pending.path.clone();
        let final_path = pending.destination.clone();
        assert_eq!(pending_path.extension().unwrap(), "part");
        assert!(!final_path.exists());
        let cancel = AtomicBool::new(true);
        assert!(encode_image(
            &RgbaImage::new(16, 12),
            OutputFormat::Png,
            90,
            &mut file,
            &cancel
        )
        .is_err());
        drop(file);
        drop(pending);
        assert!(!pending_path.exists());
        assert!(!final_path.exists());
        assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 0);
    }

    #[test]
    fn image_tasks_atomic_publication_never_overwrites_a_name_collision() {
        let directory = TestDir::new();
        let source = directory.join("original.png");
        fs::write(&source, b"original source remains untouched").unwrap();
        let (mut pending, mut file) =
            create_output(&directory.0, &source, OutputFormat::Png).unwrap();
        let temporary = pending.path.clone();
        let destination = pending.destination.clone();
        fs::write(&destination, b"existing result remains untouched").unwrap();
        encode_image(
            &RgbaImage::new(8, 6),
            OutputFormat::Png,
            90,
            &mut file,
            &AtomicBool::new(false),
        )
        .unwrap();
        file.sync_all().unwrap();
        drop(file);
        assert!(pending.publish().is_err());
        drop(pending);
        assert!(!temporary.exists());
        assert_eq!(
            fs::read(destination).unwrap(),
            b"existing result remains untouched"
        );
        assert_eq!(
            fs::read(source).unwrap(),
            b"original source remains untouched"
        );
    }

    #[test]
    fn image_tasks_failed_publication_cleans_part_and_creates_no_final_result() {
        let directory = TestDir::new();
        let (mut pending, mut file) =
            create_output(&directory.0, Path::new("source.png"), OutputFormat::Png).unwrap();
        let temporary = pending.path.clone();
        // A missing destination directory forces link failure after successful encoding.
        pending.destination = directory.join("missing-directory/result.png");
        let destination = pending.destination.clone();
        encode_image(
            &RgbaImage::new(8, 6),
            OutputFormat::Png,
            90,
            &mut file,
            &AtomicBool::new(false),
        )
        .unwrap();
        drop(file);
        assert!(pending.publish().is_err());
        drop(pending);
        assert!(!temporary.exists());
        assert!(!destination.exists());
        assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 0);
    }

    #[test]
    fn image_tasks_uncommitted_publication_is_removed_on_late_cancellation() {
        let directory = TestDir::new();
        let (mut pending, mut file) =
            create_output(&directory.0, Path::new("source.png"), OutputFormat::Png).unwrap();
        let temporary = pending.path.clone();
        let destination = pending.destination.clone();
        encode_image(
            &RgbaImage::new(8, 6),
            OutputFormat::Png,
            90,
            &mut file,
            &AtomicBool::new(false),
        )
        .unwrap();
        drop(file);
        assert!(!destination.exists());
        pending.publish().unwrap();
        assert!(!temporary.exists());
        assert!(image::open(&destination).is_ok());
        // Until Success is published, the cancellation guard owns the final link too.
        drop(pending);
        assert!(!destination.exists());
    }

    #[test]
    fn image_tasks_queue_and_terminal_history_are_bounded_and_sources_released() {
        let directory = TestDir::new();
        let state = Arc::new(Mutex::new(State::default()));
        let (sender, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);
        let tasks = ImageTasks {
            sender: Some(sender),
            state,
            startup_error: None,
        };
        let ids: Vec<_> = (0..QUEUE_CAPACITY)
            .map(|_| tasks.submit_load(directory.join("missing.png")).unwrap())
            .collect();
        assert!(tasks.submit_load(directory.join("extra.png")).is_err());
        assert!(tasks.has_pending());
        assert!(!tasks.forget(ids[0]));
        for id in ids {
            assert!(tasks.cancel(id));
        }
        assert!(!tasks.has_pending());
        drop(receiver);

        let tasks = ImageTasks::with_output_dir(directory.join("results"));
        let mut first = None;
        for _ in 0..HISTORY_CAPACITY + 3 {
            let id = tasks.submit_load(directory.join("missing.png")).unwrap();
            first.get_or_insert(id);
            assert!(matches!(wait_for(&tasks, id), TaskStatus::Failed(_)));
        }
        assert!(tasks.snapshot(first.unwrap()).is_none());
        assert_eq!(tasks.state.lock().unwrap().records.len(), HISTORY_CAPACITY);
        let path = directory.join("small.png");
        RgbaImage::new(2, 2).save(&path).unwrap();
        let source = loaded_from(&tasks, &path);
        let weak = Arc::downgrade(&source);
        let id = tasks
            .submit_process(request(source.clone(), OutputFormat::Png))
            .unwrap();
        drop(source);
        assert!(matches!(
            wait_for(&tasks, id),
            TaskStatus::Success(TaskResult::Processed(_))
        ));
        // The worker may still be finishing its last loop's local request.
        let until = Instant::now() + Duration::from_secs(1);
        while weak.strong_count() > 0 && Instant::now() < until {
            std::thread::yield_now();
        }
        assert_eq!(weak.strong_count(), 0);
    }
}
