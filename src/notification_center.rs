//! Session-only notification records. Only the island's Do Not Disturb preference is saved.
use crate::extras::{Alert, AlertSource};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;

const MAX_ENTRIES: usize = 50;
const CODE_SECONDS: u64 = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SourceKey {
    Island,
    Mail,
    App(String),
    Plugin(String),
}

pub(crate) fn source_key(alert: &Alert) -> SourceKey {
    match &alert.source {
        AlertSource::Internal if alert.title == "新邮件"
            || (alert.page == crate::app::MAIL_PAGE && !alert.is_hud() && alert.meeting.is_none()) => SourceKey::Mail,
        AlertSource::Internal => SourceKey::Island,
        AlertSource::MailCode(..) => SourceKey::Mail,
        AlertSource::Messenger(client) => SourceKey::App(client.adapter().notification_id.into()),
        AlertSource::External(id) => SourceKey::App(crate::messenger::Messenger::from_notification_id(id)
            .map(|client| client.adapter().notification_id.to_owned()).unwrap_or_else(|| id.clone())),
        #[cfg(windows)]
        AlertSource::Plugin { source, .. } => SourceKey::Plugin(source.clone()),
    }
}

pub(crate) fn source_label(alert: &Alert) -> String {
    match source_key(alert) {
        SourceKey::Island => crate::tr!("岛仔提醒", "Island Alerts").into(),
        SourceKey::Mail => crate::tr!("邮件", "Mail").into(),
        SourceKey::App(id) => match crate::messenger::Messenger::from_notification_id(&id) {
            Some(crate::messenger::Messenger::Wechat) => crate::tr!("微信", "WeChat").into(),
            Some(crate::messenger::Messenger::Qq) => "QQ".into(),
            Some(crate::messenger::Messenger::WeCom) => crate::tr!("企业微信", "WeCom").into(),
            Some(crate::messenger::Messenger::Feishu) => crate::tr!("飞书", "Feishu").into(),
            Some(crate::messenger::Messenger::DingTalk) => crate::tr!("钉钉", "DingTalk").into(),
            None => if alert.display_title().trim().is_empty() { id } else { alert.display_title().into() },
        },
        SourceKey::Plugin(id) => if alert.display_title().trim().is_empty() { id } else { alert.display_title().into() },
    }
}

/// The value lives outside every display record and is never serialized or formatted for debugging.
pub(crate) struct TransientCode {
    value: String,
    received_at: f64,
    expires_at: f64,
}

impl TransientCode {
    pub(crate) fn new(value: String, now: f64, lifetime: Option<u64>) -> Self {
        Self { value, received_at: now, expires_at: now + lifetime.unwrap_or(CODE_SECONDS).min(CODE_SECONDS) as f64 }
    }

    fn live(&self, now: f64) -> bool {
        !self.value.trim().is_empty() && now.is_finite() && self.received_at.is_finite()
            && now >= self.received_at && now < self.expires_at
    }
}

#[derive(Clone)]
pub(crate) struct Entry {
    pub id: u64,
    pub alert: Alert,
    pub received_at: f64,
    pub read: bool,
    pub had_code: bool,
}

pub(crate) struct State {
    pub dnd: bool,
    pub entries: VecDeque<Entry>,
    pub filter: Option<SourceKey>,
    pub first: usize,
    pub selected: Option<u64>,
    pub message: String,
    next_id: u64,
    codes: HashMap<u64, TransientCode>,
    path: PathBuf,
}

impl Default for State {
    fn default() -> Self {
        Self {
            dnd: false, entries: VecDeque::new(), filter: None, first: 0, selected: None,
            message: String::new(), next_id: 1, codes: HashMap::new(),
            path: crate::model::config_dir().join("notification-center.json"),
        }
    }
}

#[derive(Default, serde::Deserialize, serde::Serialize)]
struct Preference {
    dnd: bool,
}

impl State {
    pub(crate) fn load() -> Self {
        Self::load_from(crate::model::config_dir().join("notification-center.json"))
    }

    fn load_from(path: PathBuf) -> Self {
        let dnd = std::fs::read(&path).ok()
            .and_then(|bytes| serde_json::from_slice::<Preference>(&bytes).ok()).unwrap_or_default().dnd;
        Self { dnd, path, ..Self::default() }
    }

    pub(crate) fn set_dnd(&mut self, enabled: bool) -> std::io::Result<()> {
        self.dnd = enabled;
        if let Some(parent) = self.path.parent() { std::fs::create_dir_all(parent)?; }
        let bytes = serde_json::to_vec(&Preference { dnd: enabled }).map_err(std::io::Error::other)?;
        crate::model::atomic_write(&self.path, &bytes)
    }

    pub(crate) fn record(&mut self, alert: &Alert, now: f64, code: Option<TransientCode>) -> u64 {
        self.expire(now);
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1).expect("notification ID space exhausted");
        let mut safe = alert.clone();
        safe.notice_id = id;
        // Also mask a detected code when the caller deliberately supplied no copyable secret.
        let detected = crate::otp::extract(&safe.title, &safe.body, &[]);
        if let Some(value) = code.as_ref().map(|code| code.value.as_str()) {
            mask_record(&mut safe, value);
        }
        if let Some(value) = detected.as_ref().map(|code| code.text.as_str()) {
            mask_record(&mut safe, value);
        }
        (safe.title, safe.body) = crate::mail_privacy::mask_notification(&safe.title, &safe.body);
        let had_code = code.is_some() || detected.is_some();
        self.entries.push_front(Entry { id, alert: safe, received_at: now, read: false, had_code });
        if let Some(code) = code.filter(|code| code.live(now)) { self.codes.insert(id, code); }
        self.entries.truncate(MAX_ENTRIES);
        self.expire(now);
        id
    }

    pub(crate) fn source_groups(&self) -> Vec<(SourceKey, String, usize)> {
        let mut groups: Vec<(SourceKey, String, usize)> = Vec::new();
        for entry in &self.entries {
            let key = source_key(&entry.alert);
            if let Some(group) = groups.iter_mut().find(|group| group.0 == key) {
                group.2 += 1;
            } else {
                groups.push((key, source_label(&entry.alert), 1));
            }
        }
        groups
    }

    pub(crate) fn find(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub(crate) fn can_copy(&self, id: u64, now: f64) -> bool {
        self.code_for_copy(id, now).is_some()
    }

    pub(crate) fn code_for_copy(&self, id: u64, now: f64) -> Option<&str> {
        self.find(id)?;
        self.codes.get(&id).filter(|code| code.live(now)).map(|code| code.value.as_str())
    }

    pub(crate) fn expire(&mut self, now: f64) {
        let entries = &self.entries;
        self.codes.retain(|id, code| code.live(now) && entries.iter().any(|entry| entry.id == *id));
        if self.selected.is_some_and(|id| self.find(id).is_none()) { self.selected = None; }
    }

    pub(crate) fn mark_read(&mut self, id: u64) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) { entry.read = true; }
    }

    pub(crate) fn remove(&mut self, id: u64) {
        self.entries.retain(|entry| entry.id != id);
        self.codes.remove(&id);
        if self.selected == Some(id) { self.selected = None; }
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.codes.clear();
        self.first = 0;
        self.selected = None;
    }

    pub(crate) fn set_filter(&mut self, filter: Option<SourceKey>) {
        self.filter = filter;
        self.first = 0;
        self.selected = None;
    }

    /// Revoking reception or access removes copy access without changing past preview text.
    pub(crate) fn revoke_codes(&mut self, mut allow: impl FnMut(&Alert) -> bool) {
        for entry in &mut self.entries {
            if !allow(&entry.alert) {
                entry.had_code = false;
                self.codes.remove(&entry.id);
            }
        }
    }

    /// Tightening preview privacy destroys both the old text and its copyable secret.
    pub(crate) fn redact(&mut self, mut allow: impl FnMut(&Alert) -> bool) {
        for entry in &mut self.entries {
            if matches!(entry.alert.source, AlertSource::External(_)) && !allow(&entry.alert) {
                entry.alert.body = crate::tr!("收到新通知 · 内容已隐藏", "New notification · Preview hidden").into();
                entry.had_code = false;
                self.codes.remove(&entry.id);
            }
        }
    }
}

fn mask_record(alert: &mut Alert, code: &str) {
    alert.title = crate::mail_privacy::mask(&alert.title, code);
    alert.body = crate::mail_privacy::mask(&alert.body, code);
    if let Some((meeting, source)) = &mut alert.meeting {
        meeting.title = crate::mail_privacy::mask(&meeting.title, code);
        meeting.at = crate::mail_privacy::mask(&meeting.at, code);
        *source = crate::mail_privacy::mask(source, code);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alert(source: AlertSource, title: &str, body: &str) -> Alert {
        Alert {
            notice_id: 0, source, title: title.into(), body: body.into(), page: usize::MAX,
            at: 0.0, duration: 4.5, bluetooth: None, meeting: None, unread: None,
        }
    }

    #[test]
    fn multiple_codes_never_survive_in_recorded_display_fields() {
        let mut state = State::default();
        let original = alert(AlertSource::External("example".into()), "Example App",
            "验证码 123456\n验证码 ６５４３２１\n验证码 78\u{200b}9012");
        let id = state.record(&original, 0.0, Some(TransientCode::new("123456".into(), 0.0, None)));
        let entry = state.find(id).unwrap();
        assert!(crate::otp::extract(&entry.alert.title, &entry.alert.body, &[]).is_none());
        for code in ["123456", "６５４３２１", "78\u{200b}9012"] {
            assert!(!entry.alert.title.contains(code) && !entry.alert.body.contains(code));
        }
        assert_eq!(state.code_for_copy(id, 1.0), Some("123456"));
    }

    #[test]
    fn copy_lifetime_is_strict_and_cannot_be_extended_by_reading() {
        let mut state = State::default();
        let original = alert(AlertSource::External("example".into()), "验证码 123456", "验证码 １２３４５６ 有效期为30秒");
        let id = state.record(&original, 10.0, Some(TransientCode::new("123456".into(), 10.0, Some(30))));
        assert_eq!(state.code_for_copy(id, 39.9), Some("123456"));
        state.mark_read(id);
        assert!(!state.can_copy(id, 40.0));
        state.expire(40.0);
        assert!(!state.can_copy(id, 11.0), "expired secrets are destroyed, not merely hidden");
        let entry = state.find(id).unwrap();
        assert!(entry.had_code && entry.read);
        assert!(!entry.alert.title.contains("123456"));
        assert!(!entry.alert.body.contains("１２３４５６"));
        assert_eq!(original.title, "验证码 123456", "recording must leave the live alert alone");
        let capped = state.record(&original, 100.0, Some(TransientCode::new("123456".into(), 100.0, Some(300))));
        assert!(state.can_copy(capped, 159.9));
        assert!(!state.can_copy(capped, 160.0));
        let zero = state.record(&original, 200.0, Some(TransientCode::new("123456".into(), 200.0, Some(0))));
        assert!(!state.can_copy(zero, 200.0));
    }

    #[test]
    fn privacy_removal_and_eviction_destroy_secrets_without_reusing_ids() {
        let mut state = State::default();
        let external = alert(AlertSource::External("private".into()), "Private App", "验证码 123456");
        let hidden = state.record(&external, 0.0, Some(TransientCode::new("123456".into(), 0.0, None)));
        let internal = state.record(&alert(AlertSource::Internal, "提醒", "Keep this text"), 0.0, None);
        state.redact(|_| false);
        state.redact(|_| true);
        assert!(!state.can_copy(hidden, 1.0));
        assert!(!state.find(hidden).unwrap().had_code);
        assert_eq!(state.find(internal).unwrap().alert.body, "Keep this text");
        let removed = state.record(&external, 1.0, Some(TransientCode::new("123456".into(), 1.0, None)));
        state.selected = Some(removed);
        state.remove(removed);
        assert!(state.selected.is_none() && !state.can_copy(removed, 2.0));
        let evicted = state.record(&external, 2.0, Some(TransientCode::new("123456".into(), 2.0, None)));
        for _ in 0..MAX_ENTRIES { state.record(&external, 3.0, None); }
        assert_eq!(state.entries.len(), MAX_ENTRIES);
        assert!(state.find(evicted).is_none() && !state.can_copy(evicted, 4.0));
        assert!(state.codes.is_empty());
        let previous = state.entries.front().unwrap().id;
        state.clear();
        let next = state.record(&external, 4.0, None);
        assert!(next > previous && next != 0);
        assert!(!state.can_copy(next, 4.0), "detecting text alone never grants copy access");
    }

    #[test]
    fn revoked_copy_access_never_returns_when_reception_is_restored() {
        let mut state = State::default();
        let revoked = state.record(&alert(AlertSource::External("revoked".into()), "Private App", "验证码 123456"),
            0.0, Some(TransientCode::new("123456".into(), 0.0, None)));
        let allowed = state.record(&alert(AlertSource::External("allowed".into()), "Other App", "验证码 123456"),
            0.0, Some(TransientCode::new("123456".into(), 0.0, None)));
        let previous_body = state.find(revoked).unwrap().alert.body.clone();
        state.revoke_codes(|alert| matches!(&alert.source, AlertSource::External(id) if id == "allowed"));
        state.revoke_codes(|_| true);
        assert_eq!(state.entries.len(), 2);
        let entry = state.find(revoked).unwrap();
        assert_eq!(entry.alert.body, previous_body, "masked history survives reception changes");
        assert!(!entry.had_code);
        assert!(state.code_for_copy(revoked, 2.0).is_none());
        assert!(state.can_copy(allowed, 2.0), "other sources retain their copy access");
    }

    #[test]
    fn source_groups_use_identity_and_the_latest_display_name() {
        let mut state = State::default();
        state.record(&alert(AlertSource::External("one".into()), "Old name", ""), 0.0, None);
        state.record(&alert(AlertSource::External("two".into()), "Same name", ""), 1.0, None);
        state.record(&alert(AlertSource::External("one".into()), "Same name", ""), 2.0, None);
        let groups = state.source_groups();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0], (SourceKey::App("one".into()), "Same name".into(), 2));
        assert_eq!(groups[1].0, SourceKey::App("two".into()));
        let taskbar = alert(AlertSource::Messenger(crate::app::Messenger::Wechat), "微信", "");
        let toast = alert(AlertSource::External("Tencent.Weixin".into()), "Weixin", "");
        assert_eq!(source_key(&taskbar), source_key(&toast));
        let mut bluetooth = alert(AlertSource::Internal, "蓝牙设备", "Headphones");
        bluetooth.page = crate::app::MAIL_PAGE;
        assert_eq!(source_key(&bluetooth), SourceKey::Island);
        assert_eq!(source_key(&alert(AlertSource::Internal, "新邮件", "")), SourceKey::Mail);
        assert_eq!(source_key(&alert(AlertSource::MailCode("mail@example.com".into(), 4), "新邮件", "")), SourceKey::Mail);
        state.first = 8;
        state.selected = Some(1);
        state.set_filter(Some(SourceKey::Mail));
        assert_eq!(state.first, 0);
        assert!(state.selected.is_none());
    }

    #[test]
    fn restarting_persists_only_do_not_disturb() {
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("daozai-notification-center-{}-{nonce}", std::process::id()));
        let path = dir.join("notification-center.json");
        let mut state = State::load_from(path.clone());
        assert!(!state.dnd);
        state.record(&alert(AlertSource::External("secret.app".into()), "Secret sender", "验证码 123456"),
            0.0, Some(TransientCode::new("123456".into(), 0.0, None)));
        state.set_dnd(true).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&saved).unwrap(), serde_json::json!({ "dnd": true }));
        let restored = State::load_from(path.clone());
        assert!(restored.dnd && restored.entries.is_empty() && restored.codes.is_empty());
        state.set_dnd(false).unwrap();
        assert!(!State::load_from(path).dnd);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
