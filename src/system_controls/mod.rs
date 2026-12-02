//! 控制中心的设备操作：界面仅发送明确动作，三个后台通道各自串行执行。
use eframe::egui;
use std::{
    collections::BTreeSet,
    sync::mpsc::{self, Receiver, SyncSender},
};

pub mod admin_memory;
mod brightness;
mod memory;
mod memory_optimization;
#[cfg(windows)]
pub use memory_optimization::command as memory_optimization_command;
pub use memory_optimization::{
    MemoryRegion, OptimizeOptions, OptimizeResult, OptimizeStatus, OptimizeStep,
};
mod wifi;
#[cfg(windows)]
mod win;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Home,
    Workbench,
    AiAssistant,
    Displays,
    Wifi,
    Memory,
    SystemMemory,
    CaptureTools,
    FrameRate,
    Metrics,
    Images,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    pub id: String,
    pub name: String,
    pub level: Option<u32>,
    pub note: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Adapter {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub hardware_off: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    Open,
    Wpa2,
    System,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    pub adapter: String,
    pub ssid: Vec<u8>,
    pub name: String,
    pub signal: u32,
    pub profile: String,
    pub connected: bool,
    pub security: Security,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wifi {
    pub adapters: Vec<Adapter>,
    pub networks: Vec<Network>,
    pub note: String,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Target {
    pub pid: u32,
    pub created: u64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    pub target: Target,
    pub name: String,
    pub working_set: u64,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
    pub processes: Vec<Process>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrimResult {
    pub succeeded: usize,
    pub failed: usize,
    pub unmeasured: usize,
    pub before: u64,
    pub after: u64,
    pub note: String,
}

#[derive(Clone, PartialEq)]
pub enum Action {
    Displays,
    Brightness { id: String, level: u32 },
    WifiRead,
    WifiScan(String),
    WifiRadio { adapter: String, enabled: bool },
    WifiConnect { network: Network, password: String },
    WifiDisconnect(String),
    Memory,
    Trim(Vec<Target>),
    SystemTrim(admin_memory::Selection),
    Optimize(OptimizeOptions),
}
// Wi-Fi 密码不会随命令调试输出或诊断日志泄露。
impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WifiConnect { network, .. } => f
                .debug_struct("WifiConnect")
                .field("network", network)
                .field("password", &"[redacted]")
                .finish(),
            Self::Brightness { id, level } => {
                f.debug_tuple("Brightness").field(id).field(level).finish()
            }
            Self::WifiRadio { adapter, enabled } => f
                .debug_tuple("WifiRadio")
                .field(adapter)
                .field(enabled)
                .finish(),
            Self::WifiScan(id) => f.debug_tuple("WifiScan").field(id).finish(),
            Self::WifiDisconnect(id) => f.debug_tuple("WifiDisconnect").field(id).finish(),
            Self::Trim(targets) => f.debug_tuple("Trim").field(targets).finish(),
            Self::SystemTrim(selection) => f.debug_tuple("SystemTrim").field(selection).finish(),
            Self::Optimize(options) => f.debug_tuple("Optimize").field(options).finish(),
            other => f.write_str(match other {
                Self::Displays => "Displays",
                Self::WifiRead => "WifiRead",
                _ => "Memory",
            }),
        }
    }
}
impl Action {
    pub fn lane(&self) -> usize {
        match self {
            Self::Displays | Self::Brightness { .. } => 0,
            Self::Memory | Self::Trim(_) | Self::SystemTrim(_) | Self::Optimize(_) => 2,
            _ => 1,
        }
    }
}
pub enum Data {
    Displays(Vec<Display>),
    Wifi(Wifi),
    Memory(Memory),
    Trim(Option<Memory>, TrimResult),
    SystemTrim(Option<Memory>, admin_memory::Report),
    Optimize(Option<Memory>, OptimizeResult),
}
pub struct Event {
    pub lane: usize,
    pub result: Result<Data, String>,
}

#[derive(Default)]
pub struct State {
    pub view: View,
    pub displays: Vec<Display>,
    pub display: usize,
    pub draft: Option<u32>,
    pub wifi: Wifi,
    pub adapter: usize,
    pub network: Option<Network>,
    pub password: String,
    pub memory: Memory,
    pub selected: BTreeSet<Target>,
    pub trim: Option<TrimResult>,
    pub system_trim: Option<admin_memory::Report>,
    pub memory_processes: bool,
    pub optimize_options: OptimizeOptions,
    pub optimization: Option<OptimizeResult>,
    pub busy: [bool; 3],
    pub errors: [Option<String>; 3],
    pub read: [bool; 3],
    pub first: usize,
    pub editing: bool,
    pub capture_kind: crate::system_capture::Kind,
    pub capture_drafts: [crate::system_capture::Tool; 2],
    pub capture_message: Option<Result<(), String>>,
}
impl State {
    pub fn clear_input(&mut self) {
        self.password.clear();
        self.network = None;
        self.editing = false;
    }
    pub fn show(&mut self, view: View) {
        self.clear_input();
        self.view = view;
        self.first = 0;
    }
    pub fn apply(&mut self, event: Event) {
        self.busy[event.lane] = false;
        self.read[event.lane] = true;
        match event.result {
            Err(error) => self.errors[event.lane] = Some(error),
            Ok(data) => {
                self.errors[event.lane] = None;
                match data {
                    Data::Displays(displays) => {
                        let chosen = self.displays.get(self.display).map(|d| d.id.clone());
                        self.display = chosen
                            .and_then(|id| displays.iter().position(|d| d.id == id))
                            .unwrap_or(0);
                        self.displays = displays;
                        self.draft = None;
                    }
                    Data::Wifi(wifi) => {
                        let chosen = self.wifi.adapters.get(self.adapter).map(|a| a.id.clone());
                        self.adapter = chosen
                            .and_then(|id| wifi.adapters.iter().position(|a| a.id == id))
                            .unwrap_or(0);
                        self.network = self
                            .network
                            .as_ref()
                            .and_then(|selected| {
                                wifi.networks.iter().find(|n| {
                                    n.adapter == selected.adapter
                                        && n.ssid == selected.ssid
                                        && n.security == selected.security
                                })
                            })
                            .cloned();
                        if self
                            .network
                            .as_ref()
                            .is_none_or(|n| n.connected || !n.profile.is_empty())
                        {
                            self.password.clear();
                            self.editing = false;
                        }
                        self.wifi = wifi;
                    }
                    Data::Memory(memory) => self.set_memory(memory),
                    Data::Trim(memory, result) => {
                        if let Some(memory) = memory {
                            self.set_memory(memory);
                        }
                        self.selected.clear();
                        self.trim = Some(result);
                    }
                    Data::SystemTrim(memory, report) => {
                        if let Some(memory) = memory {
                            self.set_memory(memory);
                        }
                        self.system_trim = Some(report);
                    }
                    Data::Optimize(memory, result) => {
                        if let Some(memory) = memory {
                            self.set_memory(memory);
                        }
                        self.optimization = Some(result);
                    }
                }
            }
        }
    }
    fn set_memory(&mut self, memory: Memory) {
        self.selected
            .retain(|id| memory.processes.iter().any(|p| &p.target == id));
        self.memory = memory;
        self.first = self
            .first
            .min(self.memory.processes.len().saturating_sub(5));
    }
    pub fn requests(&self) -> Vec<Action> {
        let lanes = match self.view {
            View::Home => vec![0, 2],
            View::Displays => vec![0],
            View::Wifi => vec![1],
            View::Memory | View::SystemMemory => vec![2],
            View::Metrics | View::CaptureTools | View::FrameRate | View::Images | View::Workbench | View::AiAssistant => vec![],
        };
        lanes
            .into_iter()
            .filter(|&i| !self.busy[i] && !self.read[i])
            .map(|i| match i {
                0 => Action::Displays,
                1 => Action::WifiRead,
                _ => Action::Memory,
            })
            .collect()
    }
    pub fn begin(&mut self, action: &Action) -> bool {
        let i = action.lane();
        if self.busy[i] {
            return false;
        }
        self.busy[i] = true;
        self.errors[i] = None;
        true
    }
}

pub struct Service {
    lanes: [Option<SyncSender<Action>>; 3],
    rx: Receiver<Event>,
    tx: mpsc::Sender<Event>,
    ctx: egui::Context,
}
impl Service {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            lanes: Default::default(),
            rx,
            tx,
            ctx,
        }
    }
    pub fn submit(&mut self, action: Action) -> Result<(), String> {
        let lane = action.lane();
        if self.lanes[lane].is_none() {
            let (tx, rx) = mpsc::sync_channel(1);
            let events = self.tx.clone();
            let ctx = self.ctx.clone();
            std::thread::Builder::new()
                .name(format!("daozai-controls-{lane}"))
                .spawn(move || {
                    while let Ok(action) = rx.recv() {
                        let result = execute(action);
                        if events.send(Event { lane, result }).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                    }
                })
                .map_err(|e| e.to_string())?;
            self.lanes[lane] = Some(tx);
        }
        self.lanes[lane]
            .as_ref()
            .unwrap()
            .try_send(action)
            .map_err(|_| crate::tr!("该操作仍在处理中", "This operation is still running").into())
    }
    pub fn poll(&self) -> impl Iterator<Item = Event> + '_ {
        self.rx.try_iter()
    }
}
fn execute(action: Action) -> Result<Data, String> {
    #[cfg(windows)]
    return match action {
        Action::Displays => brightness::read().map(Data::Displays),
        Action::Brightness { id, level } => {
            brightness::set(&id, level)?;
            brightness::read().map(Data::Displays)
        }
        Action::WifiRead => wifi::read().map(Data::Wifi),
        Action::WifiScan(id) => {
            wifi::scan(&id)?;
            wifi::read().map(Data::Wifi)
        }
        Action::WifiRadio { adapter, enabled } => {
            wifi::radio(&adapter, enabled)?;
            wifi::read().map(Data::Wifi)
        }
        Action::WifiConnect { network, password } => {
            wifi::connect(&network, &password)?;
            wifi::read().map(Data::Wifi)
        }
        Action::WifiDisconnect(id) => {
            wifi::disconnect(&id)?;
            wifi::read().map(Data::Wifi)
        }
        Action::Memory => memory::read().map(Data::Memory),
        Action::Trim(targets) => {
            let mut result = memory::trim(&targets)?;
            let memory = match memory::read() {
                Ok(m) => Some(m),
                Err(error) => {
                    result.note = format!("{} 刷新失败：{error}", result.note);
                    None
                }
            };
            Ok(Data::Trim(memory, result))
        }
        Action::SystemTrim(selection) => {
            let report = admin_memory::run(selection)?;
            // Preserve the authoritative per-operation result even when process refresh fails.
            Ok(Data::SystemTrim(memory::read().ok(), report))
        }
        Action::Optimize(options) => {
            let mut result = memory_optimization::optimize(options)?;
            let memory = match memory::read() {
                Ok(memory) => Some(memory),
                Err(error) => {
                    result.note = format!(
                        "{} {}: {error}",
                        result.note,
                        crate::tr!("刷新失败", "Refresh failed")
                    );
                    None
                }
            };
            Ok(Data::Optimize(memory, result))
        }
    };
    #[cfg(not(windows))]
    {
        let _ = action;
        Err(crate::tr!(
            "此功能需要在 Windows 上运行",
            "This feature requires Windows"
        )
        .into())
    }
}

/// Synchronous narrow backend for the assistant's own correlated worker.
/// It never observes or consumes a control-center lane's completion events.
pub(crate) fn read_displays_checked() -> Result<Vec<Display>, String> {
    #[cfg(windows)]
    return brightness::read();
    #[cfg(not(windows))]
    Err("显示器状态读取仅支持 Windows".into())
}

pub(crate) fn set_brightness_checked(id: &str, percent: u32) -> Result<Display, String> {
    if percent > 100 {
        return Err("亮度必须在 0–100 之间".into());
    }
    #[cfg(windows)]
    {
        let current = brightness::read()?
            .into_iter()
            .find(|display| display.id == id)
            .ok_or("显示器已断开，请重新读取状态并生成计划")?;
        if current.level.is_none() {
            return Err("此显示器无法读取或设置亮度".into());
        }
        brightness::set(id, percent)
            .map_err(|error| format!("亮度设置请求失败，请核对显示器状态：{error}"))?;
        let observed = brightness::read()
            .map_err(|error| format!("亮度设置请求已发送，但读回失败：{error}"))?
            .into_iter()
            .find(|display| display.id == id)
            .ok_or("亮度设置请求已发送，但显示器已断开，无法读回")?;
        if observed.level.is_none() {
            return Err("亮度设置请求已发送，但无法读回当前亮度".into());
        }
        Ok(observed)
    }
    #[cfg(not(windows))]
    {
        let _ = id;
        Err("亮度设置仅支持 Windows".into())
    }
}
pub fn mib(bytes: u64) -> String {
    format!("{:.0} MB", bytes as f64 / 1048576.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn network() -> Network {
        Network {
            adapter: "a".into(),
            ssid: vec![0xff, b'&', 0x00],
            name: "网络".into(),
            signal: 80,
            profile: String::new(),
            connected: false,
            security: Security::Wpa2,
        }
    }
    #[test]
    fn brightness_scaling_uses_device_range_without_overflow() {
        assert_eq!(brightness::normalized_level(20, 60, 100), Some(50));
        assert_eq!(brightness::normalized_level(20, 0, 100), Some(0));
        assert_eq!(brightness::normalized_level(20, 120, 100), Some(100));
        assert_eq!(brightness::normalized_level(10, 10, 10), None);
        assert_eq!(brightness::device_level(20, 100, 50), Ok(60));
        assert_eq!(brightness::device_level(0, u32::MAX, 100), Ok(u32::MAX));
        assert!(brightness::device_level(20, 10, 50).is_err());
        assert!(brightness::device_level(0, 100, 101).is_err());
    }
    #[test]
    fn wifi_profile_preserves_raw_ssid_and_escapes_secrets() {
        let n = network();
        let password = "<&\"'secret";
        let (name, xml) = wifi::profile(&n, password).unwrap();
        assert_eq!(name, "Daozai-FF2600");
        assert!(xml.contains("<hex>FF2600</hex>"));
        assert!(xml.contains("&lt;&amp;&quot;&apos;secret"));
        assert!(!xml.contains(password));
        assert!(!format!(
            "{:?}",
            Action::WifiConnect {
                network: n,
                password: password.into()
            }
        )
        .contains(password));
    }
    #[test]
    fn wifi_credentials_validate_supported_security_and_key_lengths() {
        let mut n = network();
        assert!(wifi::profile(&n, "short").is_err());
        assert!(wifi::profile(&n, &"a".repeat(64))
            .unwrap()
            .1
            .contains("<keyType>networkKey</keyType>"));
        assert!(wifi::profile(&n, &"z".repeat(64)).is_err());
        assert!(wifi::profile(&n, "password\n").is_err());
        n.security = Security::System;
        assert!(wifi::profile(&n, "password").is_err());
        n.security = Security::Open;
        assert!(wifi::profile(&n, "")
            .unwrap()
            .1
            .contains("<authentication>open</authentication>"));
        n.ssid.clear();
        assert!(wifi::profile(&n, "").is_err());
    }
    #[test]
    fn reads_are_lazy_and_busy_lanes_do_not_accept_duplicate_work() {
        let mut s = State::default();
        assert_eq!(s.requests(), vec![Action::Displays, Action::Memory]);
        assert!(s.begin(&Action::Displays));
        assert!(!s.begin(&Action::Displays));
        assert_eq!(s.requests(), vec![Action::Memory]);
        s.show(View::Wifi);
        assert_eq!(s.requests(), vec![Action::WifiRead]);
        s.apply(Event {
            lane: 1,
            result: Err("权限被拒绝".into()),
        });
        assert!(s.requests().is_empty(), "错误后不自动重复请求权限");
        assert!(s.begin(&Action::WifiRead));
        assert!(s.errors[1].is_none());
    }
    #[test]
    fn system_cleanup_serializes_with_process_trim_and_preserves_partial_results() {
        use admin_memory::{Outcome, Report, Selection};
        let mut s = State::default();
        s.show(View::SystemMemory);
        assert_eq!(
            s.requests(),
            vec![Action::Memory],
            "opening the view never requests elevation"
        );
        assert!(s.begin(&Action::SystemTrim(Selection::Both)));
        assert!(!s.begin(&Action::Trim(vec![])));
        assert!(!s.begin(&Action::SystemTrim(Selection::Cache)));
        assert!(!s.begin(&Action::Optimize(OptimizeOptions::default())));
        assert!(
            s.begin(&Action::WifiRead),
            "other device lanes remain available"
        );
        s.trim = Some(TrimResult {
            succeeded: 3,
            ..Default::default()
        });
        let report = Report {
            cache: Outcome::Success,
            standby: Outcome::Privilege,
            available_before: Some(100),
            available_after: Some(90),
        };
        s.apply(Event {
            lane: 2,
            result: Ok(Data::SystemTrim(None, report.clone())),
        });
        assert_eq!(s.system_trim, Some(report));
        assert_eq!(s.trim.as_ref().unwrap().succeeded, 3);
        assert!(!s.busy[2]);
        assert!(s.requests().is_empty());
        assert!(s.begin(&Action::SystemTrim(Selection::Standby)));
        s.apply(Event {
            lane: 2,
            result: Err("cancelled".into()),
        });
        assert!(s.errors[2].is_some());
        assert!(
            s.requests().is_empty(),
            "UAC cancellation never retries automatically"
        );
    }
    #[test]
    fn system_optimization_and_process_trimming_share_one_busy_lane() {
        let mut s = State::default();
        let optimize = Action::Optimize(OptimizeOptions::default());
        assert_eq!(optimize.lane(), Action::Memory.lane());
        assert!(s.begin(&optimize));
        assert!(!s.begin(&optimize));
        assert!(!s.begin(&Action::Trim(vec![Target { pid: 7, created: 1 }])));
        assert!(!s.begin(&Action::Memory));
        s.apply(Event {
            lane: 2,
            result: Err("授权取消".into()),
        });
        assert!(
            s.requests().iter().all(|a| a.lane() != 2),
            "错误后不自动重复请求管理员权限"
        );
        assert!(s.begin(&optimize), "明确点击后允许重试");
        assert!(s.errors[2].is_none());
        s.selected.insert(Target { pid: 7, created: 1 });
        s.apply(Event {
            lane: 2,
            result: Ok(Data::Optimize(
                Some(Memory {
                    total: 16,
                    available: 8,
                    ..Default::default()
                }),
                OptimizeResult::default(),
            )),
        });
        assert_eq!(s.memory.available, 8);
        assert!(s.selected.is_empty(), "退出进程的勾选不保留");
        assert!(s.optimization.is_some());
        assert!(!s.busy[2]);
    }
    #[test]
    fn refresh_keeps_the_selected_display_by_identity() {
        let mut s = State::default();
        let a = Display {
            id: "a".into(),
            name: "A".into(),
            level: Some(50),
            note: String::new(),
        };
        let b = Display {
            id: "b".into(),
            ..a.clone()
        };
        s.displays = vec![a.clone(), b.clone()];
        s.display = 1;
        s.apply(Event {
            lane: 0,
            result: Ok(Data::Displays(vec![b, a])),
        });
        assert_eq!(s.display, 0);
        assert_eq!(s.displays[s.display].id, "b");
    }
    #[test]
    fn process_selection_does_not_follow_a_reused_pid() {
        let mut s = State::default();
        s.selected.insert(Target { pid: 7, created: 1 });
        s.apply(Event {
            lane: 2,
            result: Ok(Data::Memory(Memory {
                processes: vec![Process {
                    target: Target { pid: 7, created: 2 },
                    name: "new.exe".into(),
                    working_set: 10,
                }],
                ..Default::default()
            })),
        });
        assert!(s.selected.is_empty());
        s.selected.insert(Target { pid: 7, created: 2 });
        s.apply(Event {
            lane: 2,
            result: Ok(Data::Trim(
                None,
                TrimResult {
                    succeeded: 1,
                    note: "刷新失败".into(),
                    ..Default::default()
                },
            )),
        });
        assert!(s.selected.is_empty());
        assert_eq!(s.trim.as_ref().unwrap().succeeded, 1);
        assert_eq!(
            s.memory.processes.len(),
            1,
            "刷新失败仍保留操作结果和上次快照"
        );
    }
    #[test]
    fn leaving_a_wifi_form_discards_the_password_and_keyboard_state() {
        let mut s = State {
            password: "password".into(),
            network: Some(network()),
            editing: true,
            ..Default::default()
        };
        s.show(View::Home);
        assert!(s.password.is_empty() && s.network.is_none() && !s.editing);
    }
    #[test]
    fn wifi_refresh_updates_saved_credentials_without_losing_connection_state() {
        let mut n = network();
        n.connected = true;
        let mut networks = vec![n.clone()];
        let mut saved = n.clone();
        saved.connected = false;
        saved.profile = "saved".into();
        wifi::merge_network(&mut networks, saved);
        assert!(networks[0].connected);
        assert_eq!(networks[0].profile, "saved");
        let mut connected = networks[0].clone();
        connected.profile = "connected-profile".into();
        wifi::merge_network(&mut networks, connected);
        assert_eq!(networks[0].profile, "connected-profile");
        let mut s = State {
            network: Some(n),
            ..Default::default()
        };
        s.apply(Event {
            lane: 1,
            result: Ok(Data::Wifi(Wifi {
                networks,
                ..Default::default()
            })),
        });
        assert_eq!(s.network.as_ref().unwrap().profile, "connected-profile");
    }
    #[test]
    fn wifi_completion_checks_target_and_final_reason() {
        let mut n = network();
        n.profile = "temporary-guid".into();
        assert_eq!(
            wifi::completed(&n, &n.ssid, "temporary-guid", 0),
            Some(true)
        );
        assert_eq!(
            wifi::completed(&n, &n.ssid, "temporary-guid", 123),
            Some(false)
        );
        assert_eq!(wifi::completed(&n, b"other", "temporary-guid", 0), None);
        assert_eq!(wifi::completed(&n, &n.ssid, "other-same-ssid", 0), None);
        n.profile = "saved".into();
        assert_eq!(wifi::completed(&n, &n.ssid, "other", 0), None);
        assert_eq!(wifi::completed(&n, &n.ssid, "saved", 0), Some(true));
    }
}
