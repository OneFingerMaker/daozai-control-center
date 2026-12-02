//! Plans contain only host-owned operations. Generating a plan never approves it.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const MAX_STEPS: usize = 12;
pub const MAX_PLAN_BYTES: usize = 64 * 1024;
pub const TARGET_IDS: [&str; 4] = ["calculator", "notepad", "settings", "explorer"];
pub const TOOL_IDS: [&str; 6] = [
    "read_status",
    "set_volume",
    "set_mute",
    "set_brightness",
    "process_image",
    "open_target",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    #[default]
    DeepSeek,
    CodexCli,
}

/// No credentials or provider responses are written into this configuration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AssistantConfig {
    pub provider: ProviderKind,
    pub endpoint: String,
    pub model: String,
    pub codex_path: PathBuf,
    pub codex_model: String,
    pub credential_slot: String,
}

impl Default for AssistantConfig {
    fn default() -> Self {
        Self {
            provider: ProviderKind::DeepSeek,
            endpoint: "https://api.deepseek.com/v1".into(),
            model: "deepseek-flash".into(),
            codex_path: PathBuf::from("codex"),
            codex_model: String::new(),
            credential_slot: "primary".into(),
        }
    }
}

impl AssistantConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !valid_slot(&self.credential_slot) {
            return Err("AI 助手凭据引用无效".into());
        }
        match self.provider {
            ProviderKind::DeepSeek => {
                let url = url::Url::parse(&self.endpoint)
                    .map_err(|_| "请输入有效的 HTTPS 接口地址".to_owned())?;
                if url.scheme() != "https"
                    || url.host_str().is_none()
                    || !url.username().is_empty()
                    || url.password().is_some()
                    || url.query().is_some()
                    || url.fragment().is_some()
                {
                    return Err("接口地址须使用 HTTPS，不能含凭据、查询参数或片段".into());
                }
                if !valid_model(&self.model) {
                    return Err("请输入有效的 DeepSeek 模型名称".into());
                }
            }
            ProviderKind::CodexCli => {
                let path = self.codex_path.to_string_lossy();
                if !self.codex_path.is_absolute() || path.chars().any(char::is_control) {
                    return Err("请选择 Codex CLI 程序的完整路径".into());
                }
                #[cfg(windows)]
                if !self
                    .codex_path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
                {
                    return Err("请选择 Codex CLI 的 EXE 程序，不能使用命令脚本".into());
                }
                if !self.codex_model.is_empty() && !valid_model(&self.codex_model) {
                    return Err("Codex 模型名称无效".into());
                }
            }
        }
        Ok(())
    }

    pub fn load() -> Self {
        Self::load_from(&crate::model::config_dir().join("ai-assistant.json"))
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&crate::model::config_dir().join("ai-assistant.json"))
    }

    pub fn load_from(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .filter(|data| data.len() <= 16 * 1024)
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        let body =
            serde_json::to_vec_pretty(self).map_err(|_| "无法保存 AI 助手设置".to_owned())?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|_| "无法创建 AI 助手设置目录".to_owned())?;
        }
        crate::model::atomic_write(path, &body).map_err(|_| "无法保存 AI 助手设置".to_owned())
    }
}

pub(crate) fn valid_slot(slot: &str) -> bool {
    !slot.is_empty()
        && slot.len() <= 64
        && slot
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

fn valid_model(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 128
        && model
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'/' | b':'))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayTarget {
    pub id: String,
    pub label: String,
}

/// Only these labels and IDs leave the machine. Image pixels and local paths do not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanningContext {
    pub displays: Vec<DisplayTarget>,
    pub image_available: bool,
    pub target_ids: Vec<String>,
}

impl PlanningContext {
    pub fn new(displays: Vec<DisplayTarget>, image_available: bool) -> Self {
        Self {
            displays,
            image_available,
            target_ids: static_target_ids(),
        }
    }
}

impl Default for PlanningContext {
    fn default() -> Self {
        Self::new(Vec::new(), false)
    }
}

pub fn static_target_ids() -> Vec<String> {
    TARGET_IDS.into_iter().map(str::to_owned).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImagePreset {
    Archive,
    Share,
    Web,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tool", rename_all = "snake_case", deny_unknown_fields)]
pub enum ToolAction {
    ReadStatus,
    SetVolume { percent: u32 },
    SetMute { muted: bool },
    SetBrightness { display_id: String, percent: u32 },
    ProcessImage { preset: ImagePreset },
    OpenTarget { target_id: String },
}

impl ToolAction {
    pub fn label(&self) -> &'static str {
        match self {
            Self::ReadStatus => "读取系统状态",
            Self::SetVolume { .. } => "设置音量（同时解除静音）",
            Self::SetMute { muted: true } => "开启静音",
            Self::SetMute { muted: false } => "解除静音",
            Self::SetBrightness { .. } => "设置显示器亮度",
            Self::ProcessImage { .. } => "处理已选择的图片",
            Self::OpenTarget { .. } => "打开应用或系统入口",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub description: String,
    pub action: ToolAction,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub summary: String,
    pub steps: Vec<Step>,
}

pub fn validate_plan(plan: &Plan, context: &PlanningContext) -> Result<(), String> {
    if !text(&plan.summary, 2000) {
        return Err("计划须包含有效的任务说明".into());
    }
    if plan.steps.len() > MAX_STEPS {
        return Err("计划最多包含 12 个步骤".into());
    }
    for step in &plan.steps {
        if !text(&step.description, 500) {
            return Err("计划步骤说明无效".into());
        }
        match &step.action {
            ToolAction::SetVolume { percent } | ToolAction::SetBrightness { percent, .. }
                if *percent > 100 =>
            {
                return Err("音量和亮度须在 0–100 之间".into())
            }
            ToolAction::SetBrightness { display_id, .. }
                if !context
                    .displays
                    .iter()
                    .any(|display| &display.id == display_id) =>
            {
                return Err("计划引用了不可用的显示器，请重新生成".into())
            }
            ToolAction::ProcessImage { .. } if !context.image_available => {
                return Err("请先选择图片，再生成处理计划".into())
            }
            ToolAction::OpenTarget { target_id }
                if !TARGET_IDS.contains(&target_id.as_str())
                    || !context.target_ids.contains(target_id) =>
            {
                return Err("计划引用了未开放的应用或系统入口".into())
            }
            _ => {}
        }
    }
    Ok(())
}

fn text(value: &str, max_chars: usize) -> bool {
    !value.trim().is_empty()
        && value.chars().count() <= max_chars
        && !value
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

pub fn parse_plan(raw: &str, context: &PlanningContext) -> Result<Plan, String> {
    if raw.len() > MAX_PLAN_BYTES {
        return Err("模型返回的计划过大，请缩小任务范围".into());
    }
    let value: Value =
        serde_json::from_str(raw).map_err(|_| "模型未返回有效的 JSON 计划，请重试".to_owned())?;
    // Explicitly check action keys as well: unit variants must reject extra arguments too.
    let steps = value
        .get("steps")
        .and_then(Value::as_array)
        .ok_or_else(|| "模型返回的计划缺少步骤数组".to_owned())?;
    for step in steps {
        let action = step
            .get("action")
            .and_then(Value::as_object)
            .ok_or_else(|| "模型返回的工具操作无效".to_owned())?;
        let fields: &[&str] = match action.get("tool").and_then(Value::as_str) {
            Some("read_status") => &["tool"],
            Some("set_volume") => &["tool", "percent"],
            Some("set_mute") => &["tool", "muted"],
            Some("set_brightness") => &["tool", "display_id", "percent"],
            Some("process_image") => &["tool", "preset"],
            Some("open_target") => &["tool", "target_id"],
            _ => return Err("模型请求了未开放的工具，未执行任何操作".into()),
        };
        if action.keys().any(|key| !fields.contains(&key.as_str())) {
            return Err("模型返回了未开放的工具参数，未执行任何操作".into());
        }
    }
    let plan: Plan = serde_json::from_value(value)
        .map_err(|_| "模型返回的计划字段或参数无效，请重新生成".to_owned())?;
    validate_plan(&plan, context)?;
    Ok(plan)
}

pub fn plan_schema() -> Value {
    let object = |properties: Value, required: &[&str]| json!({"type":"object","properties":properties,"required":required,"additionalProperties":false});
    let percent = json!({"type":"integer","minimum":0,"maximum":100});
    let action = |name: &str, mut properties: Value, arguments: &[&str]| {
        properties
            .as_object_mut()
            .unwrap()
            .insert("tool".into(), json!({"type":"string","const":name}));
        let mut required = vec!["tool"];
        required.extend_from_slice(arguments);
        object(properties, &required)
    };
    object(
        json!({
            "summary":{"type":"string","minLength":1,"maxLength":2000},
            "steps":{"type":"array","maxItems":MAX_STEPS,"items":object(json!({
                "description":{"type":"string","minLength":1,"maxLength":500},
                "action":{"anyOf":[
                    action("read_status",json!({}),&[]),
                    action("set_volume",json!({"percent":percent}),&["percent"]),
                    action("set_mute",json!({"muted":{"type":"boolean"}}),&["muted"]),
                    action("set_brightness",json!({"display_id":{"type":"string"},"percent":percent}),&["display_id","percent"]),
                    action("process_image",json!({"preset":{"type":"string","enum":["archive","share","web"]}}),&["preset"]),
                    action("open_target",json!({"target_id":{"type":"string","enum":TARGET_IDS}}),&["target_id"])
                ]}
            }),&["description","action"])}
        }),
        &["summary", "steps"],
    )
}

pub fn planning_prompt(task: &str, context: &PlanningContext) -> String {
    let input = json!({
        "task":task,
        "available_tools":TOOL_IDS,
        "displays":context.displays,
        "image_available":context.image_available,
        "target_ids":context.target_ids.iter().filter(|id|TARGET_IDS.contains(&id.as_str())).collect::<Vec<_>>()
    });
    format!(
        "你是岛仔的操作计划器。只生成 JSON 计划，不执行任何操作。用户会先阅读步骤，再亲自点击开始。\n\
         计划必须符合下述 JSON Schema，summary 和 description 使用简明中文；最多 12 步。\n\
         只允许 available_tools 中的工具，显示器和应用只使用输入中已有的 ID。\n\
         set_volume 会同时解除静音，须在步骤说明中明确写出；静音使用 set_mute 的绝对布尔值。\n\
         process_image 只处理用户已选择的图片，不读取图片内容。archive 为 PNG 原尺寸；share 为 JPEG 质量80、最长边1920；web 为无损 WebP、最长边1280。\n\
         calculator/记事本/设置/资源管理器对应 calculator/notepad/settings/explorer。\n\
         不提供 shell、代码执行、任意文件路径或参数、鼠标键盘、删除、发送消息、管理员或网络开关工具。\n\
         任务缺少必要条件或包含当前不能完成的要求时，steps 返回空数组并在 summary 解释；不要声称已完成，不要用其他工具替代危险动作，也不要只执行请求的一部分。\n\
         不要输出 Markdown 代码围栏或 JSON 以外文字。\nJSON Schema:\n{}\n任务与可用上下文（JSON 数据）:\n{}",
        plan_schema(), input
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlanRevision(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Planning,
    Ready,
    Running,
    Stopping,
    Succeeded,
    Failed,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepStatus {
    Pending,
    Running,
    Succeeded,
    Failed,
    Skipped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepResult {
    pub index: usize,
    pub status: StepStatus,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepDispatch {
    pub revision: PlanRevision,
    pub index: usize,
    pub action: ToolAction,
}

/// One in-flight local action at a time; callers supply real completion receipts.
#[derive(Default)]
pub struct Runner {
    revision: PlanRevision,
    phase: Phase,
    plan: Option<Plan>,
    context: Option<PlanningContext>,
    results: Vec<StepResult>,
    next: usize,
    in_flight: Option<StepDispatch>,
    message: String,
}

impl Runner {
    pub fn revision(&self) -> PlanRevision {
        self.revision
    }
    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn plan(&self) -> Option<&Plan> {
        self.plan.as_ref()
    }
    pub fn results(&self) -> &[StepResult] {
        &self.results
    }
    pub fn message(&self) -> &str {
        &self.message
    }
    pub fn can_start(&self) -> bool {
        self.phase == Phase::Ready && self.plan.as_ref().is_some_and(|p| !p.steps.is_empty())
    }

    /// Call whenever task, configuration, selected image or available devices change.
    pub fn invalidate(&mut self) -> PlanRevision {
        // Do not forget the receipt for a local action which has already started.
        // Its completion still belongs to this run; stopping blocks every later step.
        if self.in_flight.is_some() {
            self.stop();
            return self.revision;
        }
        self.revision.0 = self
            .revision
            .0
            .checked_add(1)
            .expect("plan revision exhausted");
        self.phase = Phase::Idle;
        self.plan = None;
        self.context = None;
        self.results.clear();
        self.next = 0;
        self.in_flight = None;
        self.message.clear();
        self.revision
    }

    pub fn begin_planning(&mut self) -> PlanRevision {
        let revision = self.invalidate();
        if self.in_flight.is_none() {
            self.phase = Phase::Planning;
        }
        revision
    }

    pub fn try_begin_planning(&mut self) -> Result<PlanRevision, String> {
        if matches!(self.phase, Phase::Running | Phase::Stopping) {
            return Err("请先停止并等待当前操作返回结果，再生成新计划".into());
        }
        Ok(self.begin_planning())
    }

    pub fn accept_plan(
        &mut self,
        revision: PlanRevision,
        plan: Plan,
        context: &PlanningContext,
    ) -> Result<(), String> {
        if revision != self.revision || self.phase != Phase::Planning {
            return Err("这份计划已经过期，请重新生成".into());
        }
        validate_plan(&plan, context)?;
        self.results = (0..plan.steps.len())
            .map(|index| StepResult {
                index,
                status: StepStatus::Pending,
                message: String::new(),
            })
            .collect();
        self.context = Some(context.clone());
        self.plan = Some(plan);
        self.phase = Phase::Ready;
        self.message.clear();
        Ok(())
    }

    pub fn planning_failed(&mut self, revision: PlanRevision, message: String) -> bool {
        if revision != self.revision || self.phase != Phase::Planning {
            return false;
        }
        self.phase = Phase::Failed;
        self.message = message;
        true
    }

    pub fn start(&mut self, revision: PlanRevision) -> Result<(), String> {
        if revision != self.revision {
            return Err("计划已变化，请阅读当前计划后再开始".into());
        }
        if !self.can_start() {
            return Err("当前没有可以开始执行的计划".into());
        }
        validate_plan(self.plan.as_ref().unwrap(), self.context.as_ref().unwrap())?;
        self.phase = Phase::Running;
        self.message.clear();
        Ok(())
    }

    pub fn next_step(&mut self) -> Option<StepDispatch> {
        if self.phase != Phase::Running || self.in_flight.is_some() {
            return None;
        }
        let step = self.plan.as_ref()?.steps.get(self.next)?;
        let dispatch = StepDispatch {
            revision: self.revision,
            index: self.next,
            action: step.action.clone(),
        };
        self.results[self.next].status = StepStatus::Running;
        self.in_flight = Some(dispatch.clone());
        Some(dispatch)
    }

    pub fn complete_step(
        &mut self,
        dispatch: &StepDispatch,
        result: Result<String, String>,
    ) -> bool {
        if dispatch.revision != self.revision || self.in_flight.as_ref() != Some(dispatch) {
            return false;
        }
        self.in_flight = None;
        let (status, message) = match result {
            Ok(message) => (StepStatus::Succeeded, message),
            Err(message) => (StepStatus::Failed, message),
        };
        self.results[dispatch.index] = StepResult {
            index: dispatch.index,
            status,
            message,
        };
        self.next += 1;
        if self.phase == Phase::Stopping {
            self.phase = Phase::Stopped;
            self.skip_pending("已停止，未执行");
        } else if status == StepStatus::Failed {
            self.phase = Phase::Failed;
            self.message = "步骤执行失败，后续步骤未执行".into();
            self.skip_pending("前一步失败，未执行");
        } else if self.next == self.results.len() {
            self.phase = Phase::Succeeded;
            self.message = "全部步骤已执行，结果见本机报告".into();
        }
        true
    }

    pub fn stop(&mut self) {
        match self.phase {
            Phase::Planning => {
                // Late provider replies must no longer be accepted.
                self.revision.0 = self
                    .revision
                    .0
                    .checked_add(1)
                    .expect("plan revision exhausted");
                self.phase = Phase::Stopped;
                self.message = "已停止生成计划".into();
            }
            Phase::Running => {
                self.phase = if self.in_flight.is_some() {
                    Phase::Stopping
                } else {
                    Phase::Stopped
                };
                self.message = "已请求停止；已开始的操作以实际结果为准".into();
                self.skip_pending("已停止，未执行");
            }
            Phase::Ready => {
                self.phase = Phase::Stopped;
                self.message = "计划未执行".into();
                self.skip_pending("已停止，未执行");
            }
            _ => {}
        }
    }

    fn skip_pending(&mut self, message: &str) {
        for result in &mut self.results {
            if result.status == StepStatus::Pending {
                result.status = StepStatus::Skipped;
                result.message = message.into();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> PlanningContext {
        PlanningContext::new(
            vec![DisplayTarget {
                id: "display-1".into(),
                label: "主显示器".into(),
            }],
            true,
        )
    }
    fn plan(actions: Vec<ToolAction>) -> Plan {
        Plan {
            summary: "准备操作".into(),
            steps: actions
                .into_iter()
                .map(|action| Step {
                    description: action.label().into(),
                    action,
                })
                .collect(),
        }
    }
    fn ready(runner: &mut Runner, actions: Vec<ToolAction>) -> PlanRevision {
        let revision = runner.begin_planning();
        runner
            .accept_plan(revision, plan(actions), &context())
            .unwrap();
        revision
    }

    #[test]
    fn plan_parser_rejects_undeclared_fields_tools_and_wrong_types() {
        for raw in [
            r#"{"summary":"执行","steps":[],"shell":"calc"}"#,
            r#"{"summary":"执行","steps":[{"description":"检查","action":{"tool":"read_status","command":"calc"}}]}"#,
            r#"{"summary":"执行","steps":[{"description":"执行","action":{"tool":"shell","command":"calc"}}]}"#,
            r#"{"summary":"执行","steps":[{"description":"调整","action":{"tool":"set_volume","percent":"30"}}]}"#,
            r#"{"summary":"执行","steps":[{"description":"调整","action":{"tool":"set_volume","percent":30},"approve":true}]}"#,
        ] {
            assert!(parse_plan(raw, &context()).is_err());
        }
    }

    #[test]
    fn plan_checks_ranges_catalogue_context_and_step_limit() {
        for action in [
            ToolAction::SetVolume { percent: 101 },
            ToolAction::SetBrightness {
                display_id: "foreign".into(),
                percent: 30,
            },
            ToolAction::OpenTarget {
                target_id: "powershell".into(),
            },
        ] {
            assert!(validate_plan(&plan(vec![action]), &context()).is_err());
        }
        let no_image = PlanningContext {
            image_available: false,
            ..context()
        };
        assert!(validate_plan(
            &plan(vec![ToolAction::ProcessImage {
                preset: ImagePreset::Web
            }]),
            &no_image
        )
        .is_err());
        assert!(validate_plan(
            &plan(vec![ToolAction::ReadStatus; MAX_STEPS + 1]),
            &context()
        )
        .is_err());
        let raw = serde_json::to_string(&plan(vec![
            ToolAction::SetBrightness {
                display_id: "display-1".into(),
                percent: 0,
            },
            ToolAction::SetVolume { percent: 100 },
        ]))
        .unwrap();
        assert_eq!(parse_plan(&raw, &context()).unwrap().steps.len(), 2);
    }

    #[test]
    fn generated_plan_never_dispatches_before_explicit_current_approval() {
        let mut runner = Runner::default();
        let old = ready(&mut runner, vec![ToolAction::ReadStatus]);
        assert_eq!(runner.phase(), Phase::Ready);
        assert!(runner.next_step().is_none());
        let current = ready(&mut runner, vec![ToolAction::SetMute { muted: true }]);
        assert!(runner.start(old).is_err());
        assert!(runner.next_step().is_none());
        runner.start(current).unwrap();
        let dispatch = runner.next_step().unwrap();
        assert_eq!(dispatch.action, ToolAction::SetMute { muted: true });
        assert!(runner.next_step().is_none());
        assert!(runner.complete_step(&dispatch, Ok("实际已静音".into())));
        assert!(!runner.complete_step(&dispatch, Ok("重复回执".into())));
        assert_eq!(runner.phase(), Phase::Succeeded);
    }

    #[test]
    fn invalidation_and_stale_provider_results_cannot_approve_new_work() {
        let mut runner = Runner::default();
        let revision = runner.begin_planning();
        runner.invalidate();
        assert!(runner
            .accept_plan(revision, plan(vec![ToolAction::ReadStatus]), &context())
            .is_err());
        assert!(!runner.planning_failed(revision, "旧错误".into()));
        let revision = ready(&mut runner, vec![ToolAction::ReadStatus]);
        runner.start(revision).unwrap();
        let dispatch = runner.next_step().unwrap();
        // A task edit stops later work, but cannot erase an already-started action.
        runner.invalidate();
        assert_eq!(runner.phase(), Phase::Stopping);
        assert!(runner.complete_step(&dispatch, Ok("实际完成".into())));
        runner.invalidate();
        assert!(!runner.complete_step(&dispatch, Ok("旧完成".into())));
        assert!(runner.next_step().is_none());
    }

    #[test]
    fn stop_preserves_real_in_flight_receipt_and_blocks_remaining_actions() {
        let mut runner = Runner::default();
        let revision = ready(
            &mut runner,
            vec![
                ToolAction::ReadStatus,
                ToolAction::SetVolume { percent: 20 },
            ],
        );
        runner.start(revision).unwrap();
        let dispatch = runner.next_step().unwrap();
        runner.stop();
        assert_eq!(runner.phase(), Phase::Stopping);
        assert!(runner.next_step().is_none());
        assert_eq!(runner.results()[0].status, StepStatus::Running);
        assert_eq!(runner.results()[1].status, StepStatus::Skipped);
        assert!(runner.complete_step(&dispatch, Ok("已读取真实状态".into())));
        assert_eq!(runner.phase(), Phase::Stopped);
        assert_eq!(runner.results()[0].message, "已读取真实状态");
        assert!(runner.next_step().is_none());
        assert!(runner.start(revision).is_err());
    }

    #[test]
    fn failure_and_empty_plan_never_dispatch_more_actions() {
        let mut runner = Runner::default();
        let revision = ready(&mut runner, vec![]);
        assert!(!runner.can_start());
        assert!(runner.start(revision).is_err());
        let revision = ready(
            &mut runner,
            vec![ToolAction::ReadStatus, ToolAction::SetMute { muted: true }],
        );
        runner.start(revision).unwrap();
        let dispatch = runner.next_step().unwrap();
        runner.complete_step(&dispatch, Err("读取设备失败".into()));
        assert_eq!(runner.phase(), Phase::Failed);
        assert_eq!(runner.results()[0].status, StepStatus::Failed);
        assert_eq!(runner.results()[1].status, StepStatus::Skipped);
        assert!(runner.next_step().is_none());
    }

    #[test]
    fn stopping_planning_rejects_late_success() {
        let mut runner = Runner::default();
        let revision = runner.begin_planning();
        runner.stop();
        assert!(runner
            .accept_plan(revision, plan(vec![ToolAction::ReadStatus]), &context())
            .is_err());
        assert_eq!(runner.phase(), Phase::Stopped);
    }

    #[test]
    fn prompt_contains_metadata_only_and_warns_that_volume_unmutes() {
        let prompt = planning_prompt("音量调至20", &context());
        assert!(prompt.contains("同时解除静音"));
        assert!(prompt.contains("display-1"));
        assert!(prompt.contains("image_available"));
        assert!(!prompt.contains("source_path"));
        let schema = plan_schema();
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["properties"]["steps"]["maxItems"], MAX_STEPS);
    }

    #[test]
    fn config_does_not_contain_a_key_and_rejects_embedded_endpoint_credentials() {
        let config = AssistantConfig::default();
        assert!(config.validate().is_ok());
        let serialized = serde_json::to_string(&config).unwrap();
        assert!(!serialized.contains("api_key"));
        for endpoint in [
            "https://user:secret@example.com/v1",
            "https://example.com/v1?key=secret",
            "http://example.com/v1",
        ] {
            assert!(AssistantConfig {
                endpoint: endpoint.into(),
                ..config.clone()
            }
            .validate()
            .is_err());
        }
    }
}
