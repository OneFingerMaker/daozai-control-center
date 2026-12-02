//! Codex returns structured plans, optionally using one explicit screenshot.
//! Computer and shell tools remain disabled; only the host executes approved steps.
use super::{check_cancel, read_limited};
use crate::ai_assistant::{plan_schema, AssistantConfig, MAX_PLAN_BYTES};
use serde_json::Value;
use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};

const MAX_STDOUT: usize = 256 * 1024;
const MAX_STDERR: usize = 64 * 1024;
const PROCESS_TIMEOUT: Duration = Duration::from_secs(120);
const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const ISOLATION_ERROR: &str = "这个 Codex CLI 无法确认工具隔离，已拒绝生成计划；请使用支持隔离选项的官方 Codex 程序或选择 DeepSeek";
// Checked against the target executable, never silently ignored on older versions.
const DISABLED_FEATURES: &[&str] = &[
    "shell_tool",
    "shell_snapshot",
    "apps",
    "plugins",
    "remote_plugin",
    "hooks",
    "view_image",
    "multi_agent",
    "multi_agent_v2",
    "computer_use",
    "browser_use",
    "image_generation",
    "memories",
    "goals",
    "code_mode",
    "code_mode_host",
    "skill_search",
    "skill_mcp_dependency_install",
    "workspace_dependencies",
    "enable_request_compression",
];
const REQUIRED_EXEC_FLAGS: &[&str] = &[
    "--ignore-user-config",
    "--ignore-rules",
    "--ephemeral",
    "--output-schema",
    "--output-last-message",
    "--json",
    "--sandbox",
    "--skip-git-repo-check",
    "--strict-config",
];

pub(super) fn plan(
    config: &AssistantConfig,
    prompt: &str,
    screenshot: Option<&[u8]>,
    cancel: &Arc<AtomicBool>,
) -> Result<String, String> {
    validate_executable(&config.codex_path)?;
    let workspace = Workspace::new()?;
    let schema = workspace.path.join("plan-schema.json");
    fs::write(&schema, plan_schema().to_string()).map_err(|_| "无法准备计划格式约束".to_owned())?;
    probe_capabilities(config, &workspace, &schema, screenshot.is_some(), cancel)?;
    check_cancel(cancel)?;
    let final_path = workspace.path.join("plan.json");
    let screenshot_path = screenshot
        .map(|png| workspace.write_screenshot(png))
        .transpose()?;
    check_cancel(cancel)?;
    let mut command = isolated_command(
        config,
        &workspace.work,
        &schema,
        &final_path,
        screenshot_path.as_deref(),
    );
    // The real invocation retains the CLI's own signed-in auth store. We never read/copy it.
    let output = run_child(
        &mut command,
        prompt.as_bytes(),
        PROCESS_TIMEOUT,
        cancel,
        true,
    )?;
    if !output.success {
        return Err("Codex 未能完成计划，请检查 CLI 登录状态、模型与网络后重试".into());
    }
    reject_interaction_or_execution_events(&output.stdout)?;
    let metadata =
        fs::symlink_metadata(&final_path).map_err(|_| "Codex 没有返回计划文件".to_owned())?;
    if !metadata.file_type().is_file() || metadata.len() > MAX_PLAN_BYTES as u64 {
        return Err("Codex 返回的计划文件无效或过大".into());
    }
    let file = fs::File::open(final_path).map_err(|_| "无法读取 Codex 计划".to_owned())?;
    let bytes = read_limited(file, MAX_PLAN_BYTES, cancel)?;
    let raw = String::from_utf8(bytes).map_err(|_| "Codex 计划不是有效的 UTF-8 文本".to_owned())?;
    if raw.trim().is_empty() {
        return Err("Codex 返回了空计划，请重新生成".into());
    }
    Ok(raw)
}

fn validate_executable(path: &Path) -> Result<(), String> {
    if !path.is_absolute() || !path.is_file() {
        return Err("请选择已安装的官方 Codex 可执行程序的绝对路径".into());
    }
    let extension = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ["cmd", "bat", "ps1", "sh"].contains(&extension.as_str()) {
        return Err("请选择原生 Codex 可执行程序，不能使用命令脚本或启动包装器".into());
    }
    #[cfg(windows)]
    if extension != "exe" {
        return Err("请选择官方 Codex 的 .exe 程序".into());
    }
    Ok(())
}

/// Read-only shell commands can still read arbitrary files. Read-only sandbox alone is
/// insufficient: feature support AND the actual outgoing tool manifest must pass.
fn probe_capabilities(
    config: &AssistantConfig,
    workspace: &Workspace,
    schema: &Path,
    needs_image: bool,
    cancel: &Arc<AtomicBool>,
) -> Result<(), String> {
    let mut help = base_command(&config.codex_path, &workspace.work);
    help.env("CODEX_HOME", &workspace.probe_home)
        .args(["exec", "--help"]);
    let help = run_child(&mut help, &[], PROBE_TIMEOUT, cancel, false)?;
    let help_text = std::str::from_utf8(&help.stdout).map_err(|_| ISOLATION_ERROR)?;
    if !help.success || !execution_flags_supported(help_text, needs_image) {
        return Err(ISOLATION_ERROR.into());
    }
    let mut features = base_command(&config.codex_path, &workspace.work);
    features
        .env("CODEX_HOME", &workspace.probe_home)
        .args(["features", "list"]);
    isolation_features(&mut features);
    let features = run_child(&mut features, &[], PROBE_TIMEOUT, cancel, false)?;
    if !features.success || !features_disabled(&features.stdout) {
        return Err(ISOLATION_ERROR.into());
    }

    // No task, device context, real key or user auth store is used in this probe.
    // https://developers.openai.com/codex/config-reference
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .map_err(|_| "无法启动本机 Codex 工具隔离检查，已拒绝规划".to_owned())?;
    listener
        .set_nonblocking(true)
        .map_err(|_| ISOLATION_ERROR.to_owned())?;
    let port = listener
        .local_addr()
        .map_err(|_| ISOLATION_ERROR.to_owned())?
        .port();
    let stop = Arc::new(AtomicBool::new(false));
    let server_stop = stop.clone();
    let server_cancel = cancel.clone();
    let (sender, receiver) = mpsc::sync_channel(1);
    let server = thread::Builder::new()
        .name("ai-cli-isolation-probe".into())
        .spawn(move || {
            let result = receive_manifest(listener, &server_stop, &server_cancel);
            let _ = sender.send(result);
        })
        .map_err(|_| ISOLATION_ERROR.to_owned())?;
    let output_path = workspace.path.join("probe-plan.json");
    let mut command = isolated_command(config, &workspace.work, schema, &output_path, None);
    command
        .env("CODEX_HOME", &workspace.probe_home)
        .env("DAOZAI_PLANNER_PROBE_KEY", "fake-local-probe-key");
    for name in [
        "HTTPS_PROXY",
        "HTTP_PROXY",
        "ALL_PROXY",
        "https_proxy",
        "http_proxy",
        "all_proxy",
    ] {
        command.env_remove(name);
    }
    command
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env("no_proxy", "127.0.0.1,localhost");
    config_override(
        &mut command,
        "model_provider=\"daozai_local_planning_probe\"",
    );
    config_override(&mut command, &format!(
        "model_providers.daozai_local_planning_probe={{name=\"Daozai local isolation probe\",base_url=\"http://127.0.0.1:{port}/v1\",env_key=\"DAOZAI_PLANNER_PROBE_KEY\",wire_api=\"responses\",request_max_retries=0,stream_max_retries=0}}"
    ));
    // The loopback server always returns an error after inspecting the first request.
    let process = run_child(
        &mut command,
        b"Return only JSON: {\"summary\":\"probe\",\"steps\":[]}. Do not use tools.",
        PROBE_TIMEOUT,
        cancel,
        false,
    );
    stop.store(true, Ordering::Release);
    let _ = server.join(); // Nonblocking accept / short socket timeouts keep this bounded.
    check_cancel(cancel)?;
    let manifest = receiver
        .try_recv()
        .map_err(|_| ISOLATION_ERROR.to_owned())??;
    if process.is_err() || !safe_manifest(&manifest) {
        return Err(ISOLATION_ERROR.into());
    }
    Ok(())
}

fn execution_flags_supported(help: &str, needs_image: bool) -> bool {
    REQUIRED_EXEC_FLAGS.iter().all(|flag| help.contains(flag))
        && (!needs_image || help.contains("--image"))
}

fn features_disabled(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    DISABLED_FEATURES.iter().all(|required| {
        text.lines().any(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            fields.first() == Some(required)
                && !fields.contains(&"removed")
                && fields.last() == Some(&"false")
        })
    })
}

fn safe_manifest(value: &Value) -> bool {
    // Unknown tools fail closed, including built-in tool types without a function name.
    value
        .get("tools")
        .and_then(Value::as_array)
        .is_some_and(|tools| {
            tools.iter().all(|tool| {
                tool.get("type").and_then(Value::as_str) == Some("function")
                    && tool.get("name").and_then(Value::as_str) == Some("request_user_input")
            })
        })
}

fn base_command(executable: &Path, directory: &Path) -> Command {
    let mut command = Command::new(executable);
    command.current_dir(directory).env_clear();
    // Preserve platform runtime, CLI sign-in location, certificates and explicit proxy
    // settings, but not inherited model API keys or auto-execution overrides.
    for name in [
        "PATH",
        "HOME",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "CODEX_HOME",
        "SystemRoot",
        "WINDIR",
        "TEMP",
        "TMP",
        "TMPDIR",
        "LANG",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "HTTPS_PROXY",
        "HTTP_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
        "https_proxy",
        "http_proxy",
        "all_proxy",
        "no_proxy",
    ] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

fn isolated_command(
    config: &AssistantConfig,
    directory: &Path,
    schema: &Path,
    output: &Path,
    screenshot: Option<&Path>,
) -> Command {
    let mut command = base_command(&config.codex_path, directory);
    command
        .args([
            "--no-daemon",
            "exec",
            "--ignore-user-config",
            "--ignore-rules",
            "--ephemeral",
            "--strict-config",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "--json",
            "--color",
            "never",
        ])
        .arg("--output-schema")
        .arg(schema)
        .arg("--output-last-message")
        .arg(output)
        .arg("--cd")
        .arg(directory);
    if !config.codex_model.is_empty() {
        command.arg("--model").arg(&config.codex_model);
    }
    if let Some(path) = screenshot {
        // Only Workspace::write_screenshot can supply this host-created path.
        command.arg("--image").arg(path);
    }
    isolation_features(&mut command);
    for value in [
        "web_search=\"disabled\"",
        "mcp_servers={}",
        "project_doc_max_bytes=0",
        "plugins._default.enabled=false",
        "apps._default.enabled=false",
    ] {
        config_override(&mut command, value);
    }
    command.arg("-"); // Prompt goes to stdin; no user task becomes a command argument.
    command
}

fn isolation_features(command: &mut Command) {
    for feature in DISABLED_FEATURES {
        command.arg("--disable").arg(feature);
    }
}

fn config_override(command: &mut Command, value: &str) {
    command.arg("--config").arg(value);
}

fn receive_manifest(
    listener: TcpListener,
    stop: &AtomicBool,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    let deadline = Instant::now() + PROBE_TIMEOUT;
    loop {
        if stop.load(Ordering::Acquire)
            || cancel.load(Ordering::Acquire)
            || Instant::now() >= deadline
        {
            return Err(ISOLATION_ERROR.into());
        }
        match listener.accept() {
            Ok((mut socket, _)) => {
                socket
                    .set_read_timeout(Some(Duration::from_millis(100)))
                    .map_err(|_| ISOLATION_ERROR)?;
                socket
                    .set_write_timeout(Some(Duration::from_millis(100)))
                    .map_err(|_| ISOLATION_ERROR)?;
                let result = read_manifest(&mut socket, deadline, stop, cancel);
                let body = "{\"error\":{\"message\":\"local isolation probe complete\"}}";
                let response = format!("HTTP/1.1 400 Bad Request\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                let _ = socket.write_all(response.as_bytes());
                return result;
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(25))
            }
            Err(_) => return Err(ISOLATION_ERROR.into()),
        }
    }
}

fn read_manifest(
    socket: &mut TcpStream,
    deadline: Instant,
    stop: &AtomicBool,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 8192];
    let (header_end, length) = loop {
        probe_read(socket, &mut bytes, &mut chunk, deadline, stop, cancel)?;
        if let Some(start) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
            if start > 16 * 1024 {
                return Err(ISOLATION_ERROR.into());
            }
            let headers = std::str::from_utf8(&bytes[..start]).map_err(|_| ISOLATION_ERROR)?;
            if !headers
                .lines()
                .next()
                .is_some_and(|line| line.starts_with("POST /v1/responses "))
            {
                return Err(ISOLATION_ERROR.into());
            }
            let mut length = None;
            for line in headers.lines().skip(1) {
                let Some((name, value)) = line.split_once(':') else {
                    return Err(ISOLATION_ERROR.into());
                };
                if name.eq_ignore_ascii_case("content-encoding")
                    && !value.trim().eq_ignore_ascii_case("identity")
                {
                    return Err(ISOLATION_ERROR.into());
                }
                if name.eq_ignore_ascii_case("transfer-encoding") {
                    return Err(ISOLATION_ERROR.into());
                }
                if name.eq_ignore_ascii_case("content-length") {
                    if length.is_some() {
                        return Err(ISOLATION_ERROR.into());
                    }
                    length = value.trim().parse::<usize>().ok();
                }
            }
            let length = length
                .filter(|v| *v <= 1024 * 1024)
                .ok_or(ISOLATION_ERROR)?;
            break (start + 4, length);
        }
        if bytes.len() > 16 * 1024 {
            return Err(ISOLATION_ERROR.into());
        }
    };
    while bytes.len() < header_end + length {
        probe_read(socket, &mut bytes, &mut chunk, deadline, stop, cancel)?;
    }
    serde_json::from_slice(&bytes[header_end..header_end + length])
        .map_err(|_| ISOLATION_ERROR.into())
}

fn probe_read(
    socket: &mut TcpStream,
    bytes: &mut Vec<u8>,
    chunk: &mut [u8],
    deadline: Instant,
    stop: &AtomicBool,
    cancel: &AtomicBool,
) -> Result<(), String> {
    loop {
        if stop.load(Ordering::Acquire)
            || cancel.load(Ordering::Acquire)
            || Instant::now() >= deadline
        {
            return Err(ISOLATION_ERROR.into());
        }
        match socket.read(chunk) {
            Ok(0) => return Err(ISOLATION_ERROR.into()),
            Ok(count) => {
                bytes.extend_from_slice(&chunk[..count]);
                return Ok(());
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return Err(ISOLATION_ERROR.into()),
        }
    }
}

struct ProcessOutput {
    success: bool,
    stdout: Vec<u8>,
}

struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn collect_pipe(
    mut pipe: impl Read + Send + 'static,
    limit: usize,
    exceeded: Arc<AtomicBool>,
    interaction: Arc<AtomicBool>,
    watch_interaction: bool,
) -> Result<mpsc::Receiver<Vec<u8>>, String> {
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("ai-cli-output".into())
        .spawn(move || {
            let mut bytes = Vec::new();
            let mut chunk = [0; 8192];
            while let Ok(count) = pipe.read(&mut chunk) {
                if count == 0 {
                    break;
                }
                if bytes.len().saturating_add(count) > limit {
                    exceeded.store(true, Ordering::Release);
                    break;
                }
                bytes.extend_from_slice(&chunk[..count]);
                if watch_interaction
                    && bytes
                        .windows(b"request_user_input".len())
                        .any(|v| v == b"request_user_input")
                {
                    interaction.store(true, Ordering::Release);
                }
            }
            let _ = sender.send(bytes);
        })
        .map_err(|_| "无法读取 Codex 输出".to_owned())?;
    Ok(receiver)
}

fn run_child(
    command: &mut Command,
    input: &[u8],
    timeout: Duration,
    cancel: &AtomicBool,
    watch_interaction: bool,
) -> Result<ProcessOutput, String> {
    check_cancel(cancel)?;
    let mut child = ChildGuard(
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| "无法启动 Codex CLI，请检查可执行程序路径".to_owned())?,
    );
    let exceeded = Arc::new(AtomicBool::new(false));
    let interaction = Arc::new(AtomicBool::new(false));
    let stdout = collect_pipe(
        child.0.stdout.take().ok_or("无法读取 Codex 输出")?,
        MAX_STDOUT,
        exceeded.clone(),
        interaction.clone(),
        watch_interaction,
    )?;
    let stderr = collect_pipe(
        child.0.stderr.take().ok_or("无法读取 Codex 输出")?,
        MAX_STDERR,
        exceeded.clone(),
        Arc::new(AtomicBool::new(false)),
        false,
    )?;
    let mut stdin = child.0.stdin.take().ok_or("无法向 Codex 发送任务")?;
    // Bounded prompt, written off the UI thread. Keep process deadline active while
    // a CLI that never reads stdin is running.
    let input = input.to_vec();
    let (sent, write_result) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("ai-cli-input".into())
        .spawn(move || {
            let result = stdin.write_all(&input).is_ok();
            drop(stdin);
            let _ = sent.send(result);
        })
        .map_err(|_| "无法向 Codex 发送任务".to_owned())?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        check_cancel(cancel)?;
        if exceeded.load(Ordering::Acquire) {
            return Err("Codex 输出过大，已停止生成计划".into());
        }
        if interaction.load(Ordering::Acquire) {
            return Err("Codex 请求了交互输入；操作计划器不支持此交互，请调整任务后重试".into());
        }
        if Instant::now() >= deadline {
            return Err("Codex 生成计划超时，进程已停止".into());
        }
        match child.0.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => thread::sleep(Duration::from_millis(25)),
            Err(_) => return Err("无法读取 Codex 进程状态".into()),
        }
    };
    let remaining = || {
        deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(1))
    };
    let bytes = stdout
        .recv_timeout(remaining())
        .map_err(|_| "Codex 输出未正常结束，已停止进程".to_owned())?;
    let _ = stderr
        .recv_timeout(remaining())
        .map_err(|_| "Codex 错误输出未正常结束".to_owned())?;
    if exceeded.load(Ordering::Acquire) {
        return Err("Codex 输出过大，已停止生成计划".into());
    }
    if interaction.load(Ordering::Acquire) {
        return Err("Codex 请求了交互输入；操作计划器不支持此交互，请调整任务后重试".into());
    }
    if !write_result.recv_timeout(remaining()).unwrap_or(false) && status.success() {
        return Err("无法完整发送 Codex 任务".into());
    }
    check_cancel(cancel)?;
    Ok(ProcessOutput {
        success: status.success(),
        stdout: bytes,
    })
}

fn reject_interaction_or_execution_events(bytes: &[u8]) -> Result<(), String> {
    let mut completed = false;
    for line in bytes.split(|v| *v == b'\n').filter(|v| !v.is_empty()) {
        let event: Value = serde_json::from_slice(line)
            .map_err(|_| "Codex 没有返回有效的结构化事件".to_owned())?;
        let item = event.get("item").unwrap_or(&event);
        match item.get("type").and_then(Value::as_str) {
            Some("command_execution" | "mcp_tool_call" | "web_search" | "file_change") => {
                return Err("Codex 尝试使用规划以外的工具，已拒绝计划".into());
            }
            Some("request_user_input") => return Err("Codex 请求交互输入，未生成可执行计划".into()),
            _ => {}
        }
        if matches!(
            event.get("type").and_then(Value::as_str),
            Some("turn.failed" | "error")
        ) {
            return Err("Codex 没有正常完成计划，请检查 CLI 登录状态与模型".into());
        }
        completed |= event.get("type").and_then(Value::as_str) == Some("turn.completed");
    }
    if !completed {
        return Err("Codex 没有返回计划完成事件，已拒绝不完整响应".into());
    }
    Ok(())
}

struct Workspace {
    path: PathBuf,
    work: PathBuf,
    probe_home: PathBuf,
}
impl Workspace {
    fn new() -> Result<Self, String> {
        use ring::rand::{SecureRandom, SystemRandom};
        let mut random = [0; 16];
        SystemRandom::new()
            .fill(&mut random)
            .map_err(|_| "无法创建隔离的规划目录".to_owned())?;
        let suffix: String = random.iter().map(|v| format!("{v:02x}")).collect();
        let path = std::env::temp_dir().join(format!("daozai-planning-{suffix}"));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(&path)
            .map_err(|_| "无法创建隔离的规划目录".to_owned())?;
        let workspace = Self {
            work: path.join("work"),
            probe_home: path.join("probe-home"),
            path,
        };
        fs::create_dir(&workspace.work)
            .and_then(|_| fs::create_dir(&workspace.probe_home))
            .map_err(|_| "无法创建隔离的规划目录".to_owned())?;
        Ok(workspace)
    }

    fn write_screenshot(&self, png: &[u8]) -> Result<PathBuf, String> {
        let path = self.path.join("capture.png");
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|_| "无法准备 Codex 截图附件".to_owned())?;
        file.write_all(png)
            .map_err(|_| "无法准备 Codex 截图附件".to_owned())?;
        Ok(path)
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::ffi::OsString;

    #[test]
    fn unknown_or_execution_tools_fail_closed() {
        assert!(safe_manifest(&json!({"tools":[]})));
        assert!(safe_manifest(
            &json!({"tools":[{"type":"function","name":"request_user_input"}]})
        ));
        for tool in [
            json!({"type":"function","name":"exec_command"}),
            json!({"type":"function","name":"future_tool"}),
            json!({"type":"web_search"}),
        ] {
            assert!(!safe_manifest(&json!({"tools":[tool]})));
        }
        assert!(!safe_manifest(&json!({})));
    }

    #[test]
    fn removed_features_cannot_count_as_disabled() {
        let list = DISABLED_FEATURES
            .iter()
            .map(|v| format!("{v} stable false\n"))
            .collect::<String>();
        assert!(features_disabled(list.as_bytes()));
        assert!(!features_disabled(
            list.replace("shell_tool stable", "shell_tool removed")
                .as_bytes()
        ));
        assert!(!features_disabled(
            list.replace("shell_tool stable false", "shell_tool stable true")
                .as_bytes()
        ));
    }

    #[test]
    fn fixed_arguments_do_not_contain_a_user_task_or_shell_bypass() {
        let config = AssistantConfig::default();
        let command = isolated_command(
            &config,
            Path::new("/tmp/work"),
            Path::new("/tmp/schema"),
            Path::new("/tmp/plan"),
            None,
        );
        let args: Vec<OsString> = command.get_args().map(OsString::from).collect();
        assert!(args.contains(&OsString::from("--ignore-user-config")));
        assert!(args.contains(&OsString::from("read-only")));
        assert!(args.contains(&OsString::from("shell_tool")));
        assert!(args
            .iter()
            .all(|v| !v.to_string_lossy().contains("dangerously")));
        assert_eq!(args.last().unwrap(), "-");
    }

    #[test]
    fn screenshot_uses_a_fixed_host_file_and_probe_arguments_have_no_attachment() {
        let config = AssistantConfig::default();
        let workspace = Workspace::new().unwrap();
        let directory = workspace.path.clone();
        let png = b"test-only screenshot bytes";
        let path = workspace.write_screenshot(png).unwrap();
        assert_eq!(path, directory.join("capture.png"));
        assert_eq!(fs::read(&path).unwrap(), png);
        assert!(workspace.write_screenshot(b"replacement").is_err());
        let schema = directory.join("schema.json");
        let output = directory.join("plan.json");
        let request = isolated_command(&config, &workspace.work, &schema, &output, Some(&path));
        let args: Vec<OsString> = request.get_args().map(OsString::from).collect();
        let image_index = args
            .iter()
            .position(|arg| arg.as_os_str() == std::ffi::OsStr::new("--image"))
            .unwrap();
        assert_eq!(args[image_index + 1].as_os_str(), path.as_os_str());
        assert_eq!(
            args.iter()
                .filter(|arg| arg.as_os_str() == std::ffi::OsStr::new("--image"))
                .count(),
            1
        );
        assert!(args.contains(&OsString::from("read-only")));
        assert!(args.contains(&OsString::from("computer_use")));
        assert_eq!(args.last().unwrap(), "-");
        let probe = isolated_command(&config, &workspace.work, &schema, &output, None);
        assert!(probe
            .get_args()
            .all(|arg| arg != std::ffi::OsStr::new("--image") && arg != path.as_os_str()));
        drop(workspace);
        assert!(
            !directory.exists(),
            "the temporary screenshot must be removed"
        );
    }

    #[test]
    fn image_flag_is_required_only_for_visual_planning() {
        let text_help = REQUIRED_EXEC_FLAGS.join(" ");
        assert!(execution_flags_supported(&text_help, false));
        assert!(!execution_flags_supported(&text_help, true));
        assert!(execution_flags_supported(
            &format!("{text_help} --image"),
            true
        ));
    }

    #[test]
    fn shell_wrappers_and_relative_paths_are_rejected() {
        assert!(validate_executable(Path::new("codex")).is_err());
        assert!(validate_executable(Path::new("/missing/codex.exe")).is_err());
    }

    #[test]
    fn process_timeout_and_output_limit_stop_native_child() {
        let executable = std::env::current_exe().unwrap();
        let module = module_path!().split_once("::").unwrap().1;
        let fixture = format!("{module}::child_fixture");
        for mode in ["timeout", "large"] {
            let mut command = Command::new(&executable);
            command
                .args(["--exact", &fixture, "--ignored", "--nocapture"])
                .env("DAOZAI_AI_CHILD_FIXTURE", mode);
            let started = Instant::now();
            let result = run_child(
                &mut command,
                &[],
                Duration::from_millis(250),
                &AtomicBool::new(false),
                false,
            );
            let error = result.err().expect("the native fixture must be stopped");
            assert!(
                error.contains(if mode == "large" {
                    "输出过大"
                } else {
                    "超时"
                }),
                "{error}"
            );
            assert!(started.elapsed() < Duration::from_secs(3));
        }
    }

    #[test]
    fn cancellation_and_interaction_stop_native_child() {
        let executable = std::env::current_exe().unwrap();
        let module = module_path!().split_once("::").unwrap().1;
        let fixture = format!("{module}::child_fixture");
        for mode in ["timeout", "interaction"] {
            let mut command = Command::new(&executable);
            command
                .args(["--exact", &fixture, "--ignored", "--nocapture"])
                .env("DAOZAI_AI_CHILD_FIXTURE", mode);
            let cancel = Arc::new(AtomicBool::new(false));
            let flag = cancel.clone();
            let trigger = thread::spawn(move || {
                if mode == "timeout" {
                    thread::sleep(Duration::from_millis(100));
                    flag.store(true, Ordering::Release);
                }
            });
            let result = run_child(&mut command, &[], Duration::from_secs(3), &cancel, true);
            trigger.join().unwrap();
            let error = result.err().expect("the native fixture must be stopped");
            assert!(
                error.contains(if mode == "timeout" {
                    "已取消"
                } else {
                    "交互输入"
                }),
                "{error}"
            );
        }
    }

    #[test]
    #[ignore = "requires explicit DAOZAI_TEST_CODEX native executable; loopback/fake-key only"]
    fn installed_cli_tool_manifest_is_non_executing() {
        let mut config = AssistantConfig::default();
        config.codex_path = PathBuf::from(
            std::env::var_os("DAOZAI_TEST_CODEX").expect("explicit native CLI path required"),
        );
        config.codex_model = "gpt-5.4".into();
        validate_executable(&config.codex_path).unwrap();
        let workspace = Workspace::new().unwrap();
        let schema = workspace.path.join("plan-schema.json");
        fs::write(&schema, plan_schema().to_string()).unwrap();
        probe_capabilities(
            &config,
            &workspace,
            &schema,
            true, // Verify visual flag support; the probe itself still contains no image.
            &Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
    }

    #[test]
    #[ignore = "native subprocess fixture"]
    fn child_fixture() {
        match std::env::var("DAOZAI_AI_CHILD_FIXTURE").as_deref() {
            Ok("large") => {
                std::io::stdout()
                    .write_all(&vec![b'x'; MAX_STDOUT + 8192])
                    .unwrap();
            }
            Ok("timeout") => thread::sleep(Duration::from_secs(5)),
            Ok("interaction") => {
                println!("{{\"type\":\"request_user_input\"}}");
                std::io::stdout().flush().unwrap();
                thread::sleep(Duration::from_secs(5));
            }
            _ => panic!("fixture must be explicitly selected"),
        }
    }
}
