//! The assistant has its own Windows credential, separate from quota accounts.
use std::fmt;

pub struct SecretKey(String);

impl SecretKey {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretKey([redacted])")
    }
}

#[cfg(windows)]
fn credential(slot: &str) -> Result<keyring::Entry, String> {
    if !crate::ai_assistant::valid_slot(slot) {
        return Err("AI 助手凭据引用无效".into());
    }
    keyring::Entry::new("Daozai.AiAssistant.DeepSeek", slot)
        .map_err(|_| "无法打开 Windows 凭据管理器".into())
}

pub fn save(slot: &str, key: &str) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty()
        || key.len() > 4096
        || key.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("请输入有效的 DeepSeek API Key".into());
    }
    #[cfg(windows)]
    {
        credential(slot)?
            .set_password(key)
            .map_err(|_| "无法安全保存 AI 助手凭据".into())
    }
    #[cfg(not(windows))]
    {
        let _ = (slot, key);
        Err("当前系统不支持保存 AI 助手凭据，请在 Windows 上配置".into())
    }
}

pub fn load(slot: &str) -> Result<SecretKey, String> {
    #[cfg(windows)]
    {
        credential(slot)?
            .get_password()
            .map(SecretKey)
            .map_err(|_| "未找到 AI 助手凭据，请在连接设置中输入 API Key".into())
    }
    #[cfg(not(windows))]
    {
        let _ = slot;
        Err("当前系统不支持读取 AI 助手凭据，请在 Windows 上运行".into())
    }
}

pub fn forget(slot: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        match credential(slot)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err("无法移除 AI 助手凭据，请稍后重试".into()),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = slot;
        Err("当前系统不支持管理 AI 助手凭据".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn key_debug_never_contains_secret() {
        let secret = SecretKey("private-value".into());
        assert_eq!(secret.expose(), "private-value");
        assert_eq!(format!("{secret:?}"), "SecretKey([redacted])");
    }
    #[cfg(not(windows))]
    #[test]
    fn unsupported_platform_never_persists_or_returns_a_key() {
        assert!(save("primary", "private-value").is_err());
        assert!(load("primary").is_err());
        assert!(forget("primary").is_err());
    }
}
