//! 文字与图片剪贴板历史。附件仅在本机 clipboard-images 中保存。
//! 尊重系统敏感内容排除标记，关闭模块即停止监听；历史复制不重复入库。
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::mpsc,
};
#[path = "clipboard_image.rs"]
mod pictures;
pub use pictures::Image;

pub const MAX_RECENT: usize = 30;
pub const MAX_CHARS: usize = 20_000;
pub const MAX_PINNED: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clip {
    pub text: String,
    pub at: String,
    pub pinned: bool,
    pub image: Option<Image>,
}

#[derive(Debug, Default)]
pub struct History {
    pub items: Vec<Clip>,
    pub version: u64,
    path: Option<PathBuf>,
}

impl History {
    /// Resolve the row the person actually clicked after a concurrent clipboard update.
    pub fn index_of(&self, clip: &Clip) -> Option<usize> {
        self.items
            .iter()
            .position(|item| match (&item.image, &clip.image) {
                (Some(a), Some(b)) => a.file == b.file,
                (None, None) => item.text == clip.text,
                _ => false,
            })
    }
    pub fn push(&mut self, text: &str, at: &str) -> bool {
        if text.trim().is_empty() || text.chars().count() > MAX_CHARS {
            return false;
        }
        let pinned = match self
            .items
            .iter()
            .position(|c| c.image.is_none() && c.text == text)
        {
            Some(0) => return false,
            Some(i) => self.items.remove(i).pinned,
            None => false,
        };
        self.items.insert(
            0,
            Clip {
                text: text.into(),
                at: at.into(),
                pinned,
                image: None,
            },
        );
        let removed = self.trim();
        if self.changed() {
            self.cleanup(&removed);
        }
        true
    }
    fn promote_image(&mut self, image: Image, at: &str) -> bool {
        let before = self.items.clone();
        let pinned = match self
            .items
            .iter()
            .position(|c| c.image.as_ref().is_some_and(|v| v.file == image.file))
        {
            Some(0) => return false,
            Some(i) => self.items.remove(i).pinned,
            None => false,
        };
        let Some(mut removed) = self.room_for_image(image.bytes) else {
            self.items = before;
            return false;
        };
        self.items.insert(
            0,
            Clip {
                text: format!("[图片] {} × {}", image.width, image.height),
                at: at.into(),
                pinned,
                image: Some(image),
            },
        );
        removed.extend(self.trim());
        if self.changed() {
            self.cleanup(&removed);
            true
        } else {
            self.items = before;
            false
        }
    }
    fn trim(&mut self) -> Vec<Image> {
        let mut recent = 0;
        let mut removed = Vec::new();
        self.items.retain(|c| {
            let keep = c.pinned || {
                recent += 1;
                recent <= MAX_RECENT
            };
            if !keep {
                if let Some(image) = &c.image {
                    removed.push(image.clone());
                }
            }
            keep
        });
        removed
    }
    fn image_bytes(&self) -> u64 {
        self.items
            .iter()
            .filter_map(|c| c.image.as_ref())
            .map(|v| v.bytes)
            .sum()
    }
    fn room_for_image(&mut self, size: u64) -> Option<Vec<Image>> {
        let pinned: u64 = self
            .items
            .iter()
            .filter(|c| c.pinned)
            .filter_map(|c| c.image.as_ref())
            .map(|v| v.bytes)
            .sum();
        if pinned.saturating_add(size) > pictures::MAX_TOTAL_BYTES {
            return None;
        }
        let mut removed = Vec::new();
        while self.image_bytes().saturating_add(size) > pictures::MAX_TOTAL_BYTES {
            let i = self
                .items
                .iter()
                .rposition(|c| !c.pinned && c.image.is_some())?;
            removed.push(self.items.remove(i).image.unwrap());
        }
        Some(removed)
    }
    pub fn remove(&mut self, index: usize) {
        if index < self.items.len() {
            let removed = self
                .items
                .remove(index)
                .image
                .into_iter()
                .collect::<Vec<_>>();
            if self.changed() {
                self.cleanup(&removed);
            }
        }
    }
    pub fn clear_recent(&mut self) {
        let removed = self
            .items
            .iter()
            .filter(|c| !c.pinned)
            .filter_map(|c| c.image.clone())
            .collect::<Vec<_>>();
        self.items.retain(|c| c.pinned);
        if self.changed() {
            self.cleanup(&removed);
        }
    }
    pub fn toggle_pin(&mut self, index: usize) -> bool {
        let pins = self.items.iter().filter(|c| c.pinned).count();
        let Some(item) = self.items.get_mut(index) else {
            return false;
        };
        if !item.pinned && pins >= MAX_PINNED {
            return false;
        }
        item.pinned = !item.pinned;
        self.changed();
        true
    }
    fn to_json(&self) -> Vec<u8> {
        let rows: Vec<_> = self
            .items
            .iter()
            .map(|c| {
                let mut row = serde_json::json!({"pinned":c.pinned,"text":c.text,"at":c.at});
                if let Some(image) = &c.image {
                    row["image"] = serde_json::to_value(image).unwrap();
                }
                row
            })
            .collect();
        serde_json::to_vec(&rows).unwrap_or_default()
    }
    pub fn from_json(raw: &[u8]) -> Self {
        let rows: Vec<serde_json::Value> = serde_json::from_slice(raw).unwrap_or_default();
        let mut bytes = 0u64;
        let items = rows
            .iter()
            .filter_map(|row| {
                let text = row.get("text")?.as_str()?.to_string();
                let image = if let Some(value) = row.get("image") {
                    let image: Image = serde_json::from_value(value.clone()).ok()?;
                    if !image.valid()
                        || bytes.saturating_add(image.bytes) > pictures::MAX_TOTAL_BYTES
                    {
                        return None;
                    }
                    bytes += image.bytes;
                    Some(image)
                } else {
                    None
                };
                if text.is_empty() && image.is_none() {
                    return None;
                }
                Some(Clip {
                    text,
                    at: row.get("at").and_then(|v| v.as_str()).unwrap_or("").into(),
                    pinned: row.get("pinned").and_then(|v| v.as_bool()).unwrap_or(true),
                    image,
                })
            })
            .take(MAX_PINNED + MAX_RECENT)
            .collect();
        Self {
            items,
            ..Default::default()
        }
    }
    fn path() -> PathBuf {
        crate::model::config_dir().join("clipboard.json")
    }
    pub fn load() -> Self {
        Self::load_from(Self::path())
    }
    fn load_from(path: PathBuf) -> Self {
        let mut history = std::fs::read(&path)
            .map(|raw| Self::from_json(&raw))
            .unwrap_or_default();
        let root = pictures::directory(&path);
        history.items.retain(|c| {
            c.image.as_ref().is_none_or(|image| {
                pictures::owned_path(&root, &image.file)
                    .ok()
                    .and_then(|p| std::fs::symlink_metadata(p).ok())
                    .is_some_and(|m| {
                        m.is_file() && !m.file_type().is_symlink() && m.len() == image.bytes
                    })
            })
        });
        history.path = Some(path);
        history
    }
    fn image_root(&self) -> Option<PathBuf> {
        self.path.as_ref().map(|p| pictures::directory(p))
    }
    fn cleanup(&self, images: &[Image]) {
        let Some(root) = self.image_root() else {
            return;
        };
        for image in images {
            if !self
                .items
                .iter()
                .any(|c| c.image.as_ref().is_some_and(|v| v.file == image.file))
            {
                pictures::delete_owned(&root, image);
            }
        }
    }
    fn changed(&mut self) -> bool {
        self.version = self.version.wrapping_add(1);
        if let Some(path) = &self.path {
            if let Some(parent) = path.parent() {
                if std::fs::create_dir_all(parent).is_err() {
                    return false;
                }
            }
            crate::model::atomic_write(path, &self.to_json()).is_ok()
        } else {
            true
        }
    }
}

#[derive(Default)]
struct Thumbnail {
    pixels: Option<Arc<image::RgbaImage>>,
    texture: Option<eframe::egui::TextureHandle>,
    loading: bool,
    failed: bool,
}
struct CopyJob {
    receiver: mpsc::Receiver<Result<(), String>>,
}
#[derive(Default)]
struct Assets {
    images: HashMap<String, Thumbnail>,
    loading: usize,
    copy: Option<CopyJob>,
}

#[derive(Clone)]
pub struct Shared {
    pub history: Arc<Mutex<History>>,
    pub enabled: Arc<AtomicBool>,
    assets: Arc<Mutex<Assets>>,
}
impl Shared {
    pub fn new(enabled: bool) -> Self {
        Self {
            history: Arc::new(Mutex::new(History::load())),
            enabled: Arc::new(AtomicBool::new(enabled)),
            assets: Default::default(),
        }
    }
    pub fn set_enabled(&self, on: bool) {
        let _history = self.lock();
        self.enabled.store(on, Ordering::Release);
    }
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }
    pub fn lock(&self) -> std::sync::MutexGuard<'_, History> {
        self.history.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn assets(&self) -> std::sync::MutexGuard<'_, Assets> {
        self.assets.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn record_update(&self, text: &str, from_history: bool) -> bool {
        !from_history && self.record(text)
    }
    pub fn record(&self, text: &str) -> bool {
        if !self.is_enabled() {
            return false;
        }
        let at = chrono::Local::now().format("%H:%M").to_string();
        let mut history = self.lock();
        self.is_enabled() && history.push(text, &at)
    }
    /// Worker-only: decode/encode and save without holding the UI's history lock.
    pub fn record_image(&self, pixels: image::RgbaImage) -> bool {
        if !self.is_enabled() {
            return false;
        }
        let Ok(prepared) = pictures::prepare(pixels) else {
            return false;
        };
        let (root, existing) = {
            let h = self.lock();
            (
                h.image_root(),
                h.items
                    .iter()
                    .filter_map(|c| c.image.as_ref())
                    .find(|v| {
                        v.fingerprint == prepared.fingerprint
                            && v.width == prepared.width
                            && v.height == prepared.height
                    })
                    .cloned(),
            )
        };
        let Some(root) = root else {
            return false;
        };
        let at = chrono::Local::now().format("%H:%M").to_string();
        if let Some(existing) = existing {
            if pictures::read_owned(&root, &existing).is_ok_and(|bytes| bytes == prepared.png) {
                let mut history = self.lock();
                return self.is_enabled() && history.promote_image(existing, &at);
            }
        }
        let Ok(image) = pictures::save(&root, &prepared) else {
            return false;
        };
        if !self.is_enabled() {
            pictures::delete_owned(&root, &image);
            return false;
        }
        let changed = {
            let mut h = self.lock();
            self.is_enabled() && h.promote_image(image.clone(), &at)
        };
        if !changed {
            pictures::delete_owned(&root, &image);
        }
        if changed {
            self.assets().images.insert(
                image.file.clone(),
                Thumbnail {
                    pixels: Some(prepared.thumbnail),
                    ..Default::default()
                },
            );
            self.prune_assets();
        }
        changed
    }
    pub fn prune_assets(&self) {
        let files: HashSet<_> = self
            .lock()
            .items
            .iter()
            .filter_map(|c| c.image.as_ref())
            .map(|v| v.file.clone())
            .collect();
        self.assets().images.retain(|file, _| files.contains(file));
    }
    pub fn thumbnail(
        &self,
        image: &Image,
        ctx: &eframe::egui::Context,
    ) -> Option<eframe::egui::TextureHandle> {
        let pixels = {
            let mut assets = self.assets();
            let item = assets.images.entry(image.file.clone()).or_default();
            if let Some(texture) = &item.texture {
                return Some(texture.clone());
            }
            item.pixels.clone()
        };
        if let Some(pixels) = pixels {
            let texture = ctx.load_texture(
                format!("clipboard-{}", image.file),
                eframe::egui::ColorImage::from_rgba_unmultiplied(
                    [pixels.width() as usize, pixels.height() as usize],
                    pixels.as_raw(),
                ),
                eframe::egui::TextureOptions::LINEAR,
            );
            self.assets()
                .images
                .entry(image.file.clone())
                .or_default()
                .texture = Some(texture.clone());
            return Some(texture);
        }
        let root = self.lock().image_root()?;
        {
            let mut assets = self.assets();
            let item = assets.images.get(&image.file)?;
            if item.loading || item.failed {
                return None;
            }
            if assets.loading >= 2 {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return None;
            }
            assets.loading += 1;
            assets.images.get_mut(&image.file)?.loading = true;
        }
        let image = image.clone();
        let file = image.file.clone();
        let shared = self.clone();
        let repaint = ctx.clone();
        if std::thread::Builder::new()
            .name("clipboard-thumbnail".into())
            .spawn(move || {
                let pixels = pictures::read_owned(&root, &image)
                    .and_then(|bytes| pictures::decode_png(&bytes))
                    .and_then(|pixels| {
                        if pixels.dimensions() != (image.width, image.height) {
                            return Err("剪贴板图片尺寸不一致".into());
                        }
                        Ok(Arc::new(image::imageops::thumbnail(&pixels, 112, 64)))
                    });
                let mut assets = shared.assets();
                assets.loading = assets.loading.saturating_sub(1);
                let item = assets.images.entry(image.file).or_default();
                item.loading = false;
                match pixels {
                    Ok(p) => item.pixels = Some(p),
                    Err(_) => item.failed = true,
                };
                drop(assets);
                repaint.request_repaint();
            })
            .is_err()
        {
            let mut assets = self.assets();
            assets.loading = assets.loading.saturating_sub(1);
            if let Some(item) = assets.images.get_mut(&file) {
                item.loading = false;
                item.failed = true;
            }
        }
        None
    }
    pub fn begin_image_copy(
        &self,
        image: &Image,
        ctx: &eframe::egui::Context,
    ) -> Result<(), String> {
        let root = self.lock().image_root().ok_or("图片记录尚未保存")?;
        let mut assets = self.assets();
        if assets.copy.is_some() {
            return Err("上一张图片仍在复制，请稍候".into());
        }
        let image = image.clone();
        let repaint = ctx.clone();
        let (sender, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("clipboard-image-copy".into())
            .spawn(move || {
                let result = pictures::read_owned(&root, &image).and_then(|bytes| {
                    let pixels = pictures::decode_png(&bytes)?;
                    if pixels.dimensions() != (image.width, image.height) {
                        return Err("剪贴板图片尺寸不一致".into());
                    }
                    crate::image_task_platform::copy_history_image(&pixels, &bytes)
                });
                let _ = sender.send(result);
                repaint.request_repaint();
            })
            .map_err(|_| "无法启动图片复制".to_owned())?;
        assets.copy = Some(CopyJob { receiver });
        Ok(())
    }
    pub fn copy_pending(&self) -> bool {
        self.assets().copy.is_some()
    }
    pub fn poll_image_copy(&self) -> Option<Result<(), String>> {
        let mut assets = self.assets();
        let result = match assets.copy.as_ref()?.receiver.try_recv() {
            Ok(r) => Some(r),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("图片复制意外结束，请重试".into())),
        };
        if result.is_some() {
            assets.copy = None;
        }
        result
    }
}
impl Default for Shared {
    fn default() -> Self {
        Self::new(true)
    }
}

/// 列表里的一行预览：换行与连续空白压成一个空格。
pub fn preview(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---------------------------------------------------------------- Windows 监听

/// 剪贴板监听的持有者；销毁时让监听线程退出并注销系统监听，不等待线程结束。
pub struct Watcher {
    #[cfg(windows)]
    stop: Arc<win::Stop>,
}

#[cfg(windows)]
impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.request();
    }
}

#[cfg(windows)]
pub fn watch(shared: Shared, repaint: impl Fn() + Send + 'static) -> Option<Watcher> {
    let stop = Arc::new(win::Stop::default());
    let thread_stop = stop.clone();
    std::thread::Builder::new()
        .name("daozai-clipboard".into())
        .spawn(move || {
            // 启动失败（极少见）时剪贴板页只是没有新记录，不影响其他功能。
            let _ = win::run(shared, Box::new(repaint), &thread_stop);
        })
        .ok()?;
    Some(Watcher { stop })
}

#[cfg(not(windows))]
pub fn watch(_shared: Shared, _repaint: impl Fn() + Send + 'static) -> Option<Watcher> {
    Some(Watcher {})
}

#[cfg(windows)]
pub(crate) const HISTORY_COPY_FORMAT: &str = "Daozai.ClipboardHistoryCopy";

#[cfg(windows)]
pub fn copy_history(text: &str) -> bool {
    use clipboard_win::{raw, register_format, Clipboard};
    let Some(format) = register_format(HISTORY_COPY_FORMAT) else {
        return false;
    };
    let Ok(_clipboard) = Clipboard::new_attempts(10) else {
        return false;
    };
    raw::set_string(text).is_ok() && raw::set_without_clear(format.get(), &[1]).is_ok()
}

/// Copy a sensitive value without adding it to app, Windows, or cloud clipboard history.
#[cfg(windows)]
pub fn copy_sensitive(text: &str) -> Result<(), String> {
    win::copy_sensitive(text)
}

#[cfg(not(windows))]
pub fn copy_sensitive(_text: &str) -> Result<(), String> {
    Err("当前平台不支持受保护的验证码复制".into())
}

#[cfg(windows)]
mod win {
    use super::Shared;
    use std::cell::{Cell, RefCell};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HGLOBAL, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Ole::CF_UNICODETEXT;
    use windows::Win32::UI::WindowsAndMessaging::*;

    const WM_CLIPBOARDUPDATE: u32 = 0x031D;

    const SENSITIVE_FORMATS: [(&str, &[u8]); 3] = [
        // The listener's excluded() checks presence of this format.
        ("ExcludeClipboardContentFromMonitorProcessing", &[1]),
        ("CanIncludeInClipboardHistory", &0u32.to_le_bytes()),
        ("CanUploadToCloudClipboard", &0u32.to_le_bytes()),
    ];

    fn sensitive_formats() -> Result<[(u32, &'static [u8]); 3], String> {
        let mut formats = [(0, &[][..]); 3];
        for (target, (name, payload)) in formats.iter_mut().zip(SENSITIVE_FORMATS) {
            let format = clipboard_win::register_format(name)
                .ok_or("无法注册剪贴板隐私标记")?;
            *target = (format.get(), payload);
        }
        Ok(formats)
    }

    struct SensitiveClipboardOwner(HWND);

    impl Drop for SensitiveClipboardOwner {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }

    pub(super) fn copy_sensitive(text: &str) -> Result<(), String> {
        use clipboard_win::{options::NoClear, raw, Clipboard};
        // CF_UNICODETEXT terminates at NUL; reject truncation before changing the clipboard.
        if text.is_empty() || text.contains('\0') || text.len() > i32::MAX as usize {
            return Err("验证码内容无效，无法复制".into());
        }
        let formats = sensitive_formats()?;
        // EmptyClipboard needs a real owner. The invisible window lives until after
        // Clipboard drops, and all formats are published under the same native lock.
        let owner = SensitiveClipboardOwner(unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
            .map_err(|_| "无法创建受保护的剪贴板窗口")?
        });
        let _clipboard = Clipboard::new_attempts_for(owner.0.0, 10)
            .map_err(|_| "剪贴板正被占用，请稍后重试")?;
        raw::empty().map_err(|_| "无法清空剪贴板，请重试")?;
        // Install every privacy marker before the secret. Failure may leave only
        // markers, never unmarked text. Do not use set_string(), which clears them.
        for (format, payload) in formats {
            raw::set_without_clear(format, payload)
                .map_err(|_| "无法设置剪贴板隐私标记，未复制验证码")?;
        }
        // clipboard-win owns movable HGLOBALs until SetClipboardData succeeds;
        // allocation/locking/write failures free them without logging the content.
        raw::set_string_with(text, NoClear)
            .map_err(|_| "无法复制验证码，请重试".to_owned())
    }

    #[cfg(test)]
    mod sensitive_tests {
        use super::*;

        #[test]
        fn sensitive_copy_formats_exclude_monitor_history_and_cloud() {
            // Registering/inspecting format IDs never opens or replaces the user's clipboard.
            let formats = sensitive_formats().unwrap();
            let names: Vec<_> = formats
                .iter()
                .map(|(id, _)| clipboard_win::raw::format_name_big(*id).unwrap())
                .collect();
            assert_eq!(
                names,
                [
                    "ExcludeClipboardContentFromMonitorProcessing",
                    "CanIncludeInClipboardHistory",
                    "CanUploadToCloudClipboard",
                ]
            );
            assert!(!formats[0].1.is_empty(), "exclusion must be a materialized format");
            for (_, payload) in &formats[1..] {
                assert_eq!(*payload, 0u32.to_le_bytes());
            }
            let mut ids = formats.map(|(id, _)| id);
            ids.sort_unstable();
            assert!(ids[0] != 0 && ids.windows(2).all(|pair| pair[0] != pair[1]));
        }

        #[test]
        fn sensitive_copy_rejects_truncated_values_before_touching_clipboard() {
            assert!(copy_sensitive("").is_err());
            let malformed = "private-code\0trailing";
            let error = copy_sensitive(malformed).unwrap_err();
            assert!(!error.contains("private-code"));
            assert!(!error.contains("trailing"));
        }
    }

    struct State {
        shared: Shared,
        repaint: Box<dyn Fn() + Send>,
        sequence: Cell<u32>,
    }

    /// 监听线程建好消息窗口后登记线程号；持有者销毁时先置位再读线程号，两边总有一方看到对方。
    #[derive(Default)]
    pub struct Stop {
        requested: std::sync::atomic::AtomicBool,
        thread: std::sync::atomic::AtomicU32,
    }
    impl Stop {
        pub fn request(&self) {
            use std::sync::atomic::Ordering::SeqCst;
            self.requested.store(true, SeqCst);
            let thread = self.thread.load(SeqCst);
            if thread != 0 {
                unsafe {
                    let _ = PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0));
                }
            }
        }
        fn register(&self) -> bool {
            use std::sync::atomic::Ordering::SeqCst;
            self.thread.store(
                unsafe { windows::Win32::System::Threading::GetCurrentThreadId() },
                SeqCst,
            );
            !self.requested.load(SeqCst)
        }
    }
    thread_local! { static STATE: RefCell<Option<State>> = const { RefCell::new(None) }; }

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if msg == WM_CLIPBOARDUPDATE {
            STATE.with(|state| {
                if let Some(state) = state.borrow().as_ref() {
                    if state.shared.is_enabled() {
                        let sequence = GetClipboardSequenceNumber();
                        if sequence != 0 && state.sequence.replace(sequence) == sequence {
                            return;
                        }
                        let changed = match read_update(hwnd) {
                            Some(Update::Text(text)) => state.shared.record(&text),
                            Some(Update::Png(bytes)) => super::pictures::decode_png(&bytes)
                                .ok()
                                .is_some_and(|pixels| state.shared.record_image(pixels)),
                            Some(Update::Dib(bytes)) => super::pictures::decode_dib(&bytes)
                                .ok()
                                .is_some_and(|pixels| state.shared.record_image(pixels)),
                            None => false,
                        };
                        if changed {
                            (state.repaint)();
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }

    /// 密码管理器、远程桌面等会给敏感内容加上这些格式，表示不要进入剪贴板历史。
    unsafe fn excluded() -> bool {
        let exclude = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        let ignore = RegisterClipboardFormatW(w!("Clipboard Viewer Ignore"));
        if (exclude != 0 && IsClipboardFormatAvailable(exclude).is_ok())
            || (ignore != 0 && IsClipboardFormatAvailable(ignore).is_ok())
        {
            return true;
        }
        // 值为 DWORD 0 表示不允许进入历史。
        let history = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
        if history == 0 || IsClipboardFormatAvailable(history).is_err() {
            return false;
        }
        let Ok(handle) = GetClipboardData(history) else {
            return true;
        };
        let memory = HGLOBAL(handle.0);
        let ptr = GlobalLock(memory) as *const u32;
        if ptr.is_null() {
            return true;
        }
        let allowed = GlobalSize(memory) >= 4 && *ptr != 0;
        let _ = GlobalUnlock(memory);
        !allowed
    }

    enum Update {
        Text(String),
        Png(Vec<u8>),
        Dib(Vec<u8>),
    }

    unsafe fn memory_bytes(format: u32, max: usize) -> Option<Vec<u8>> {
        let handle = GetClipboardData(format).ok()?;
        let memory = HGLOBAL(handle.0);
        let len = GlobalSize(memory);
        if len == 0 || len > max {
            return None;
        }
        let ptr = GlobalLock(memory) as *const u8;
        if ptr.is_null() {
            return None;
        }
        let mut data = Vec::new();
        let result = if data.try_reserve_exact(len).is_ok() {
            data.extend_from_slice(std::slice::from_raw_parts(ptr, len));
            Some(data)
        } else {
            None
        };
        let _ = GlobalUnlock(memory);
        result
    }

    unsafe fn read_update(hwnd: HWND) -> Option<Update> {
        let png = RegisterClipboardFormatW(w!("PNG"));
        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(hwnd).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if !opened {
            return None;
        }
        let result = (|| {
            if excluded() {
                return None;
            }
            let from_history = clipboard_win::register_format(super::HISTORY_COPY_FORMAT)
                .is_some_and(|format| IsClipboardFormatAvailable(format.get()).is_ok());
            if from_history {
                return None;
            }
            if png != 0 && IsClipboardFormatAvailable(png).is_ok() {
                return memory_bytes(png, super::pictures::MAX_ENCODED_BYTES as usize)
                    .map(Update::Png);
            }
            for format in [17u32, 8u32] {
                // CF_DIBV5, CF_DIB: never inspect file-drop paths.
                if IsClipboardFormatAvailable(format).is_ok() {
                    return memory_bytes(format, super::pictures::MAX_NATIVE_BYTES)
                        .map(Update::Dib);
                }
            }
            if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_err() {
                return None;
            }
            let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let memory = HGLOBAL(handle.0);
            let ptr = GlobalLock(memory) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let max = (GlobalSize(memory) / 2).min(super::MAX_CHARS * 2 + 1);
            let mut len = 0;
            while len < max && *ptr.add(len) != 0 {
                len += 1;
            }
            let text = (len <= super::MAX_CHARS * 2)
                .then(|| String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len)));
            let _ = GlobalUnlock(memory);
            text.map(Update::Text)
        })();
        let _ = CloseClipboard();
        result
    }

    pub fn run(
        shared: Shared,
        repaint: Box<dyn Fn() + Send>,
        stop: &Stop,
    ) -> windows::core::Result<()> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = w!("DaozaiClipboardWatcher");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance.into(),
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                None,
                instance,
                None,
            )?;
            // 消息窗口建好后线程已有消息队列，此后投递的 WM_QUIT 不会丢。
            if !stop.register() {
                let _ = DestroyWindow(hwnd);
                return Ok(());
            }
            STATE.with(|state| {
                *state.borrow_mut() = Some(State {
                    shared,
                    repaint,
                    sequence: Cell::new(0),
                })
            });
            AddClipboardFormatListener(hwnd)?;
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = RemoveClipboardFormatListener(hwnd);
            let _ = DestroyWindow(hwnd);
            STATE.with(|state| *state.borrow_mut() = None);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn dropping_the_watcher_ends_the_listener_thread() {
        // 先停后启和启动后再停两种顺序都必须让线程退出，不能留下常驻的监听窗口。
        for stop_first in [true, false] {
            let stop = Arc::new(win::Stop::default());
            let thread_stop = stop.clone();
            let shared = Shared {
                history: Default::default(),
                enabled: Arc::new(AtomicBool::new(false)),
                assets: Default::default(),
            };
            if stop_first {
                stop.request();
            }
            let (done, finished) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = win::run(shared, Box::new(|| {}), &thread_stop);
                let _ = done.send(());
            });
            if !stop_first {
                std::thread::sleep(std::time::Duration::from_millis(200));
                stop.request();
            }
            finished
                .recv_timeout(std::time::Duration::from_secs(3))
                .expect("监听线程应在停止后退出");
        }
    }

    fn image_shared() -> (Shared, std::path::PathBuf) {
        static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "daozai-clipboard-images-test-{}-{serial}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let history = History::load_from(dir.join("clipboard.json"));
        (
            Shared {
                history: Arc::new(Mutex::new(history)),
                enabled: Arc::new(AtomicBool::new(true)),
                assets: Default::default(),
            },
            dir,
        )
    }
    fn pixels(value: u8) -> image::RgbaImage {
        image::RgbaImage::from_pixel(24, 16, image::Rgba([value, 20, 40, 128]))
    }

    #[test]
    fn clipboard_images_persist_dedupe_and_clear_only_owned_unpinned_attachments() {
        let (shared, dir) = image_shared();
        std::fs::write(dir.join("user.png"), b"user file").unwrap();
        assert!(shared.record("旧文字"));
        assert!(shared.record_image(pixels(1)));
        let image = shared.lock().items[0].image.clone().unwrap();
        let path = pictures::owned_path(
            &pictures::directory(&dir.join("clipboard.json")),
            &image.file,
        )
        .unwrap();
        assert!(path.is_file());
        assert!(
            !shared.record_image(pixels(1)),
            "same image at top does not repeat"
        );
        assert!(shared.record("新文字"));
        assert!(
            shared.record_image(pixels(1)),
            "external image copy promotes the existing row"
        );
        assert_eq!(
            shared
                .lock()
                .items
                .iter()
                .filter(|c| c.image.is_some())
                .count(),
            1
        );
        assert!(shared.lock().toggle_pin(0));
        assert!(shared.record_image(pixels(2)));
        let unpinned = shared.lock().items[0].image.clone().unwrap();
        let mut reopened = History::load_from(dir.join("clipboard.json"));
        assert_eq!(reopened.items, shared.lock().items);
        reopened.clear_recent();
        assert_eq!(reopened.items.len(), 1);
        assert!(reopened.items[0].pinned);
        assert!(path.is_file());
        assert!(!pictures::owned_path(
            &pictures::directory(&dir.join("clipboard.json")),
            &unpinned.file
        )
        .unwrap()
        .exists());
        reopened.remove(0);
        assert!(!path.exists());
        assert_eq!(std::fs::read(dir.join("user.png")).unwrap(), b"user file");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn clipboard_image_rows_cannot_delete_external_paths_and_text_json_stays_compatible() {
        let legacy = br#"[{"text":"old","at":"08:00"},{"text":"new","pinned":false}]"#;
        let history = History::from_json(legacy);
        assert!(history.items[0].pinned);
        assert!(!history.items[1].pinned);
        assert!(history.items.iter().all(|c| c.image.is_none()));
        let invalid = serde_json::json!([{"text":"image","image":{"file":"../user.png","width":1,"height":1,"bytes":1,"fingerprint":1}}]);
        assert!(History::from_json(&serde_json::to_vec(&invalid).unwrap())
            .items
            .is_empty());
        let (shared, dir) = image_shared();
        shared.set_enabled(false);
        assert!(!shared.record_image(pixels(1)));
        assert!(shared.lock().items.is_empty());
        assert!(!dir.join("clipboard-images").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn clipboard_image_budget_preserves_pins_and_row_identity_after_new_copy() {
        let (shared, dir) = image_shared();
        shared.record_image(pixels(1));
        shared.lock().toggle_pin(0);
        let pinned = shared.lock().items[0].clone();
        shared.record("interleaved");
        let index = shared.lock().index_of(&pinned).unwrap();
        assert_eq!(index, 1);
        let mut h = shared.lock();
        h.items[index].image.as_mut().unwrap().bytes = pictures::MAX_TOTAL_BYTES;
        let before = h.items.clone();
        assert!(h.room_for_image(1).is_none());
        assert_eq!(h.items, before);
        drop(h);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn clipboard_missing_image_copy_reports_error_without_changing_history() {
        let (shared, dir) = image_shared();
        shared.record_image(pixels(7));
        let image = shared.lock().items[0].image.clone().unwrap();
        let before = shared.lock().items.clone();
        pictures::delete_owned(&pictures::directory(&dir.join("clipboard.json")), &image);
        shared
            .begin_image_copy(&image, &eframe::egui::Context::default())
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            if let Some(result) = shared.poll_image_copy() {
                assert!(result.is_err());
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(shared.lock().items, before);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn history_copy_preserves_order_but_external_copy_promotes() {
        let shared = Shared {
            history: Default::default(),
            enabled: Arc::new(AtomicBool::new(true)),
            assets: Default::default(),
        };
        shared.lock().items.clear();
        shared.record("较早的一条");
        shared.record("最近的一条");
        let before = shared.lock().items.clone();
        assert!(!shared.record_update("较早的一条", true));
        assert_eq!(shared.lock().items, before);
        assert!(shared.record_update("较早的一条", false));
        assert_eq!(shared.lock().items[0].text, "较早的一条");
    }
    #[test]
    fn history_dedupes_caps_and_keeps_pins() {
        let mut h = History::default();
        assert!(!h.push("   \n", "09:00"), "空白不记录");
        assert!(h.push("a", "09:00") && h.push("b", "09:01"));
        assert!(!h.push("b", "09:02"), "与最新一条相同不重复记录");
        assert!(h.push("a", "09:03"));
        assert_eq!(
            h.items.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(h.items[0].at, "09:03");
        h.items[1].pinned = true; // b
        for i in 0..(MAX_RECENT + 5) {
            h.push(&format!("n{i}"), "10:00");
        }
        assert_eq!(h.items.iter().filter(|c| !c.pinned).count(), MAX_RECENT);
        assert!(
            h.items.iter().any(|c| c.text == "b" && c.pinned),
            "固定的不会被挤掉"
        );
        h.clear_recent();
        assert_eq!(h.items.len(), 1);
        assert!(
            !h.push(&"x".repeat(MAX_CHARS + 1), "10:00"),
            "超长内容不记录"
        );
    }

    #[test]
    fn reopening_restores_history_and_respects_manual_cleanup() {
        let path = std::env::temp_dir().join(format!("daozai-clip-{}.json", std::process::id()));
        std::fs::write(&path, br#"[{"text":"old","at":"08:00"}]"#).unwrap();
        let mut history = History::load_from(path.clone());
        assert!(history.items[0].pinned);
        history.push("保留", "09:00");
        history.push("删除", "09:01");
        history.remove(0);
        let mut reopened = History::load_from(path.clone());
        assert_eq!(reopened.items, history.items);
        reopened.clear_recent();
        let final_history = History::load_from(path.clone());
        assert_eq!(final_history.items.len(), 1);
        assert_eq!(final_history.items[0].text, "old");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn pinned_round_trip_and_preview() {
        let mut h = History::default();
        h.push("第一行\n第二行  末尾", "08:00");
        h.push("临时", "08:01");
        h.items[1].pinned = true;
        let back = History::from_json(&h.to_json());
        assert_eq!(back.items, h.items);
        assert_eq!(preview(&back.items[1].text), "第一行 第二行 末尾");
        assert!(History::from_json(b"not json").items.is_empty());
    }
}
