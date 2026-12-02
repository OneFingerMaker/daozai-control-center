//! Network/CLI planners return unapproved plans. This module has no executor access.
use crate::ai_assistant::{
    parse_plan, planning_prompt, AssistantConfig, Plan, PlanRevision, PlanningContext,
    ProviderKind, ScreenContext, MAX_PLAN_BYTES,
};
use crate::ai_assistant_desktop::ScreenSnapshot;
use base64::Engine;
use serde_json::{json, Value};
use std::{
    io::Read,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::Duration,
};

#[path = "ai_assistant_provider_codex.rs"]
mod codex;

const MAX_HTTP_BYTES: usize = 256 * 1024;
const MAX_SCREENSHOT_BYTES: usize = 8 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
const CANCELLED: &str = "已取消生成计划";

/// The revision belongs to the UI's Runner; a late reply cannot approve an old task.
pub struct PlanningResult {
    pub revision: PlanRevision,
    pub result: Result<Plan, String>,
}

pub struct PlanningJob {
    receiver: mpsc::Receiver<PlanningResult>,
    cancel: Arc<AtomicBool>,
    revision: PlanRevision,
    completed: bool,
}

impl PlanningJob {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    /// Nonblocking: HTTP and child-process work never runs on the UI thread.
    pub fn poll(&mut self) -> Option<PlanningResult> {
        if self.completed {
            return None;
        }
        match self.receiver.try_recv() {
            Ok(mut result) => {
                self.completed = true;
                if self.cancel.load(Ordering::Acquire) {
                    result.result = Err(CANCELLED.into());
                }
                Some(result)
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.completed = true;
                Some(PlanningResult {
                    revision: self.revision,
                    result: Err("计划生成任务意外结束，请重试".into()),
                })
            }
        }
    }
}

impl Drop for PlanningJob {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub fn begin(
    config: &AssistantConfig,
    task: &str,
    context: PlanningContext,
    snapshot: Option<Arc<ScreenSnapshot>>,
    revision: PlanRevision,
) -> Result<PlanningJob, String> {
    config.validate()?;
    validate_snapshot(&context, snapshot.as_deref())?;
    if task.trim().is_empty() || task.len() > 16 * 1024 || task.contains('\0') {
        return Err("请输入任务，长度不能超过 16 KB".into());
    }
    let prompt = planning_prompt(task, &context);
    if prompt.len() > 48 * 1024 {
        return Err("任务与设备信息过长，请缩短任务后重试".into());
    }
    // The planner receives only the explicitly attached pixels, never local
    // execution bindings or native window handles from the snapshot object.
    let screenshot = snapshot.map(|screen| screen.png.clone());
    let config = config.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name("ai-plan".into())
        .spawn(move || {
            let result = (|| {
                check_cancel(&flag)?;
                let raw = match config.provider {
                    ProviderKind::DeepSeek => {
                        // This assistant has its own credential slot, separate from quota accounts.
                        let key = crate::ai_assistant_secrets::load(&config.credential_slot)?;
                        deepseek(
                            &config,
                            &prompt,
                            key.expose(),
                            screenshot.as_ref().map(|png| png.as_slice()),
                            &flag,
                        )?
                    }
                    ProviderKind::CodexCli => codex::plan(
                        &config,
                        &prompt,
                        screenshot.as_ref().map(|png| png.as_slice()),
                        &flag,
                    )?,
                };
                check_cancel(&flag)?;
                parse_plan(&raw, &context)
            })();
            let _ = sender.send(PlanningResult { revision, result });
        })
        .map_err(|_| "无法启动计划生成任务".to_owned())?;
    Ok(PlanningJob {
        receiver,
        cancel,
        revision,
        completed: false,
    })
}

/// Bind the displayed local preview to the exact image attached to this request.
/// A missing or stale attachment never falls back to a text-only plan.
fn validate_snapshot(
    context: &PlanningContext,
    snapshot: Option<&ScreenSnapshot>,
) -> Result<(), String> {
    validate_attachment(
        context.screen.as_ref(),
        snapshot.map(|snapshot| {
            (
                &snapshot.context,
                snapshot.pixels.dimensions(),
                snapshot.png.as_slice(),
            )
        }),
    )
}

fn validate_attachment(
    expected: Option<&ScreenContext>,
    attached: Option<(&ScreenContext, (u32, u32), &[u8])>,
) -> Result<(), String> {
    let (screen, pixels_dimensions, png) = match (expected, attached) {
        (None, None) => return Ok(()),
        (Some(screen), Some((actual, dimensions, png))) if screen == actual => {
            (screen, dimensions, png)
        }
        _ => return Err("截图与当前任务不匹配，请重新截图后生成计划".into()),
    };
    screen.validate()?;
    if png.is_empty() || png.len() > MAX_SCREENSHOT_BYTES {
        return Err("截图为空或超过 8 MiB，请重新截图后生成计划".into());
    }
    let dimensions =
        image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png)
            .into_dimensions()
            .map_err(|_| "截图不是有效的 PNG，请重新截图".to_owned())?;
    if dimensions != (screen.width, screen.height) || pixels_dimensions != dimensions {
        return Err("截图尺寸与预览不一致，请重新截图后生成计划".into());
    }
    Ok(())
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        Err(CANCELLED.into())
    } else {
        Ok(())
    }
}

fn deepseek_request(model: &str, prompt: &str, screenshot: Option<&[u8]>) -> Value {
    // JSON mode requires the word JSON and an example, in addition to the schema.
    // https://api-docs.deepseek.com/guides/json_mode/
    // https://api-docs.deepseek.com/guides/vision/
    let content = match screenshot {
        Some(png) => json!([
            {"type":"text","text":prompt},
            {"type":"image_url","image_url":{
                "url":format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)),
                "detail":"original"
            }}
        ]),
        None => json!(prompt),
    };
    json!({
        "model": model,
        "messages": [
            {"role":"system","content":"只生成操作计划的 JSON，不执行任何操作。JSON 示例：{\"summary\":\"读取当前系统状态\",\"steps\":[{\"description\":\"读取当前系统状态\",\"action\":{\"tool\":\"read_status\"}}]}"},
            {"role":"user","content":content}
        ],
        "response_format":{"type":"json_object"},
        "max_tokens":4096,
        "stream":false
    })
}

fn deepseek(
    config: &AssistantConfig,
    prompt: &str,
    key: &str,
    screenshot: Option<&[u8]>,
    cancel: &AtomicBool,
) -> Result<String, String> {
    if key.trim().is_empty() || key.len() > 4096 || key.chars().any(char::is_control) {
        return Err("请重新保存有效的 DeepSeek API Key".into());
    }
    check_cancel(cancel)?;
    let endpoint = chat_endpoint(&config.endpoint)?;
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(10))
        .timeout(REQUEST_TIMEOUT)
        .build();
    let body = deepseek_request(&config.model, prompt, screenshot).to_string();
    // Never log the Request, Authorization header, transport error, or raw error body.
    let response = agent
        .post(endpoint.as_str())
        .set("Authorization", &format!("Bearer {key}"))
        .set("Content-Type", "application/json")
        .send_string(&body);
    check_cancel(cancel)?;
    let response = match response {
        Ok(response) => response,
        Err(ureq::Error::Status(400, _)) if screenshot.is_some() => {
            return Err("模型接口拒绝了截图或规划参数，请确认所选模型支持图片后重试".into())
        }
        Err(ureq::Error::Status(status, _)) => return Err(http_error(status)),
        Err(ureq::Error::Transport(error)) => {
            return Err(if error.kind() == ureq::ErrorKind::Io {
                "连接模型失败或请求超时，请检查网络与接口地址后重试"
            } else {
                "连接模型失败，请检查网络与接口地址后重试"
            }
            .into());
        }
    };
    let bytes = read_limited(response.into_reader(), MAX_HTTP_BYTES, cancel)?;
    decode_deepseek(&bytes)
}

fn chat_endpoint(base: &str) -> Result<url::Url, String> {
    let mut url = url::Url::parse(base).map_err(|_| "模型接口地址无效".to_owned())?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("模型接口须使用不含凭据与查询参数的 HTTPS 地址".into());
    }
    let path = format!("{}/chat/completions", url.path().trim_end_matches('/'));
    url.set_path(&path);
    Ok(url)
}

fn http_error(status: u16) -> String {
    match status {
        401 | 403 => "模型认证失败，请检查 API Key 与服务权限".into(),
        402 => "模型账户余额不足，请检查账户".into(),
        429 => "模型请求过于频繁，请稍后重试".into(),
        500..=599 => "模型服务暂时不可用，请稍后重试".into(),
        _ => format!("模型接口返回 HTTP {status}，请检查接口地址与模型设置"),
    }
}

fn read_limited(
    mut reader: impl Read,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        check_cancel(cancel)?;
        let count = reader
            .read(&mut chunk)
            .map_err(|_| "读取模型响应失败或超时".to_owned())?;
        if count == 0 {
            break;
        }
        if bytes.len().saturating_add(count) > limit {
            return Err("模型响应过大，已拒绝这份计划".into());
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
    check_cancel(cancel)?;
    Ok(bytes)
}

fn decode_deepseek(bytes: &[u8]) -> Result<String, String> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|_| "模型响应不是有效的 JSON".to_owned())?;
    if value.get("error").is_some_and(|v| !v.is_null()) {
        return Err("模型服务返回错误，请检查配置后重试".into());
    }
    let choices = value
        .get("choices")
        .and_then(Value::as_array)
        .filter(|choices| choices.len() == 1)
        .ok_or("模型没有返回唯一的完整计划")?;
    let choice = &choices[0];
    match choice.get("finish_reason").and_then(Value::as_str) {
        Some("stop") => {}
        Some("length") => return Err("模型计划被截断，请缩短任务后重新生成".into()),
        Some("content_filter") => return Err("模型未能为这个任务生成计划".into()),
        _ => return Err("模型没有正常完成计划，已拒绝部分响应".into()),
    }
    let message = choice.get("message").ok_or("模型计划内容缺失")?;
    if message
        .get("tool_calls")
        .is_some_and(|v| !v.is_null() && !v.as_array().is_some_and(Vec::is_empty))
        || message.get("function_call").is_some_and(|v| !v.is_null())
    {
        return Err("模型尝试调用未开放的工具，已拒绝响应".into());
    }
    let content = message
        .get("content")
        .and_then(Value::as_str)
        .ok_or("模型计划内容缺失")?;
    if content.trim().is_empty() {
        return Err("模型返回了空 JSON 内容，请重新生成计划".into());
    }
    if content.len() > MAX_PLAN_BYTES {
        return Err("模型计划过大，已拒绝响应".into());
    }
    Ok(content.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_is_text_only_json_mode_without_execution_tools() {
        let value = deepseek_request("deepseek-flash", "将音量调到 30%", None);
        assert_eq!(value["response_format"]["type"], "json_object");
        assert_eq!(value["model"], "deepseek-flash");
        assert!(value.get("tools").is_none());
        assert_eq!(value["messages"][1]["content"], "将音量调到 30%");
        assert!(value["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("JSON 示例"));
    }

    fn sample_png(width: u32, height: u32) -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(width, height, image::Rgba([11, 22, 33, 255]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn screenshot_request_attaches_only_the_explicit_png_with_text_json_mode() {
        let png = sample_png(2, 1);
        let value = deepseek_request("deepseek-flash", "点击截图中的按钮", Some(&png));
        let content = value["messages"][1]["content"].as_array().unwrap();
        assert_eq!(content.len(), 2);
        assert_eq!(content[0], json!({"type":"text","text":"点击截图中的按钮"}));
        assert_eq!(content[1]["type"], "image_url");
        assert_eq!(content[1]["image_url"]["detail"], "original");
        let data = content[1]["image_url"]["url"].as_str().unwrap();
        assert_eq!(
            base64::engine::general_purpose::STANDARD
                .decode(data.strip_prefix("data:image/png;base64,").unwrap())
                .unwrap(),
            png
        );
        assert_eq!(value["response_format"]["type"], "json_object");
        assert!(value.get("tools").is_none());
        assert!(!value.to_string().contains("source_path"));
    }

    #[test]
    fn screenshots_require_matching_identity_preview_dimensions_and_bounded_png() {
        let screen = ScreenContext {
            id: 7,
            width: 2,
            height: 1,
            target_label: "本次窗口".into(),
        };
        let png = sample_png(2, 1);
        let attached = Some((&screen, (2, 1), png.as_slice()));
        assert!(validate_attachment(None, None).is_ok());
        assert!(validate_attachment(Some(&screen), attached).is_ok());
        assert!(validate_attachment(None, attached).is_err());
        assert!(validate_attachment(Some(&screen), None).is_err());
        let mut stale = screen.clone();
        stale.id += 1;
        assert!(validate_attachment(Some(&stale), attached).is_err());
        assert!(validate_attachment(Some(&screen), Some((&screen, (1, 2), &png))).is_err());
        let wrong_size = sample_png(1, 1);
        assert!(validate_attachment(Some(&screen), Some((&screen, (2, 1), &wrong_size))).is_err());
        assert!(validate_attachment(Some(&screen), Some((&screen, (2, 1), b"not-png"))).is_err());
        let too_large = vec![0; MAX_SCREENSHOT_BYTES + 1];
        assert!(validate_attachment(Some(&screen), Some((&screen, (2, 1), &too_large))).is_err());
        let mut over_dimensions = screen.clone();
        over_dimensions.width = 2049;
        assert!(validate_attachment(
            Some(&over_dimensions),
            Some((&over_dimensions, (2049, 1), &png))
        )
        .is_err());
    }

    #[test]
    fn rejects_blank_truncated_and_tool_call_responses_without_echoing_them() {
        for (reason, content) in [("stop", "   "), ("length", "{\"secret\":\"test-key\"")] {
            let response =
                json!({"choices":[{"finish_reason":reason,"message":{"content":content}}]});
            let error = decode_deepseek(response.to_string().as_bytes()).unwrap_err();
            assert!(!error.contains("test-key"));
        }
        let response = json!({"choices":[{"finish_reason":"stop","message":{"content":"{}","tool_calls":[{}]}}]});
        assert!(decode_deepseek(response.to_string().as_bytes()).is_err());
        let response = json!({"choices":[{"finish_reason":"stop","message":{"content":"{}","tool_calls":null}}]});
        assert_eq!(
            decode_deepseek(response.to_string().as_bytes()).unwrap(),
            "{}"
        );
        assert!(decode_deepseek(br#"{"error":{"message":"test-key"}}"#)
            .unwrap_err()
            .contains("服务返回错误"));
    }

    #[test]
    fn response_limit_and_cancellation_are_enforced() {
        let cancel = AtomicBool::new(false);
        assert!(read_limited(&b"12345"[..], 4, &cancel).is_err());
        cancel.store(true, Ordering::Release);
        assert_eq!(read_limited(&b"{}"[..], 4, &cancel).unwrap_err(), CANCELLED);
    }

    #[test]
    fn endpoint_does_not_accept_embedded_credentials_or_redirect_routes() {
        assert_eq!(
            chat_endpoint("https://api.deepseek.com/v1/")
                .unwrap()
                .as_str(),
            "https://api.deepseek.com/v1/chat/completions"
        );
        for endpoint in [
            "http://example.test",
            "https://key@example.test",
            "https://example.test?key=secret",
        ] {
            assert!(chat_endpoint(endpoint).is_err());
        }
    }
}
