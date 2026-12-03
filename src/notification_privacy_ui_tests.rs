//! 每应用正文隐私通过真实接收入口和设置交互验证，测试数据不写入用户目录。
use super::*;
use crate::extras::{Alert, AlertSource};

fn receive(h: &mut H, id: &str, body: &str) {
    h.app.receive_notification("Example App".into(), id.into(), body.into());
}

fn external(id: &str, body: &str) -> Alert {
    Alert {notice_id:0,
        source: AlertSource::External(id.into()), title: "Example App".into(), body: body.into(),
        page: usize::MAX, at: 0.0, duration: 4.5, bluetooth: None, meeting: None, unread: None,
    }
}

#[test]
fn notification_privacy_old_preferences_inherit_global_and_round_trip_without_content() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    let path = crate::model::config_dir().join("notification-apps.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, r#"[
        {"id":"private.app","name":"Private App","enabled":false},
        {"id":"public.app","name":"Public App","enabled":true},
        {"id":"invalid.preference","name":"Legacy App","enabled":true,"hide_preview":"invalid"}
    ]"#).unwrap();
    h.app.notification_apps = crate::model::NotificationApps::load();
    assert_eq!(h.app.notification_apps.items.len(), 3);
    assert!(!h.app.notification_apps.hide_preview("private.app"));
    assert!(!h.app.notification_apps.hide_preview("invalid.preference"));
    assert!(!h.app.notification_preview_allowed("public.app"), "全局默认仍为隐藏");
    h.app.settings.notification_preview = true;
    assert!(h.app.notification_preview_allowed("public.app"));
    h.app.set_notification_app_hide_preview("private.app", true);
    assert!(!h.app.notification_apps.observe("private.app", "Private App"), "隐私开关不能重新启用接收");
    h.app.settings.read_notifications = true;
    receive(&mut h, "public.app", "Only in memory: secret message");
    let loaded = crate::model::NotificationApps::load();
    assert_eq!(loaded.items, h.app.notification_apps.items);
    assert!(loaded.hide_preview("private.app"));
    assert!(!loaded.hide_preview("public.app"));
    let saved = std::fs::read_to_string(path).unwrap();
    assert!(!saved.contains("secret message"));
    let rows: serde_json::Value = serde_json::from_str(&saved).unwrap();
    for row in rows.as_array().unwrap() {
        assert_eq!(row.as_object().unwrap().len(), 4, "只持久化标识、名称、接收与隐私偏好");
    }
}

#[test]
fn notification_privacy_receive_respects_global_per_app_masking_and_receive_off() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    for english in [false, true] {
        crate::locale::set(if english { crate::locale::Language::English } else { crate::locale::Language::Chinese });
        let hidden = if english { "New notification · Preview hidden" } else { "收到新通知 · 内容已隐藏" };
        h.app.settings.read_notifications = true;
        h.app.notification_apps.observe("private.app", "Example App");
        h.app.notification_apps.observe("public.app", "Example App");
        h.app.notification_apps.items.iter_mut().find(|row| row.0 == "private.app").unwrap().2 = true;
        h.app.set_notification_app_hide_preview("private.app", true);
        for global in [false, true] {
            h.app.settings.notification_preview = global;
            h.app.alerts.clear();
            receive(&mut h, "private.app", "Sensitive message");
            receive(&mut h, "public.app", "Safe\npreview\ttext");
            assert_eq!(h.app.alerts[0].body, hidden);
            assert_eq!(h.app.alerts[1].body, if global { "Safepreviewtext" } else { hidden });
        }
        h.app.alerts.clear();
        receive(&mut h, "public.app", "验证码 123456，请勿泄露");
        assert_eq!(h.app.alerts.back().unwrap().body, "验证码 ••••••，请勿泄露");
        assert!(h.app.history.is_empty(), "外部通知继续只在内存队列显示，不新增通知历史");
        assert!(!h.app.pending.iter().any(|cmd| matches!(cmd, crate::app::Cmd::Notify(..))));
        h.app.alerts.clear();
        h.app.notification_apps.items.iter_mut().find(|row| row.0 == "private.app").unwrap().2 = false;
        let bell = h.app.notification_bell_until;
        h.app.set_notification_app_hide_preview("private.app", false);
        receive(&mut h, "private.app", "Still off");
        assert!(h.app.alerts.is_empty());
        assert_eq!(h.app.notification_bell_until, bell);
        h.app.settings.read_notifications = false;
        receive(&mut h, "public.app", "No permission");
        assert!(h.app.alerts.is_empty());
        h.app.settings.read_notifications = true;
        h.app.settings.notifications = false;
        receive(&mut h, "public.app", "Master off");
        assert!(h.app.alerts.is_empty());
        h.app.settings.notifications = true;
    }
    crate::locale::set(crate::locale::Language::Chinese);
}

#[test]
fn notification_privacy_redacts_existing_external_states_without_restoring_or_touching_taskbar_alerts() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.notification_preview = true;
    h.app.settings.read_notifications = true;
    h.app.settings.wechat_notifications = true;
    h.app.notification_apps.observe("private.app", "Private App");
    h.app.notification_apps.observe("public.app", "Public App");
    h.app.alerts.push_back(external("private.app", "Queued secret"));
    h.app.alerts.push_back(external("public.app", "Public preview"));
    h.app.notice = Some(external("private.app", "Current secret"));
    h.app.hud_notice = Some(external("private.app", "HUD secret"));
    // 外部通知当前不进入历史；仍验证历史容器里的外部来源也会被清除。
    h.app.history.push_back(external("private.app", "Historical secret"));
    h.app.history.push_back(Alert { source: AlertSource::Internal, ..external("", "Internal reminder") });
    let unread = crate::app::Unread { source: crate::app::Messenger::Wechat, pid: 42, window: 77 };
    h.app.receive_messenger_reminder(unread);
    let taskbar = h.app.alerts.back().unwrap().clone();
    assert_eq!(taskbar.source, AlertSource::Messenger(crate::app::Messenger::Wechat));
    assert!(taskbar.body.contains("请到微信查看"));
    h.app.set_notification_app_hide_preview("private.app", true);
    let hidden = "收到新通知 · 内容已隐藏";
    assert_eq!(h.app.alerts[0].body, hidden);
    assert_eq!(h.app.notice.as_ref().unwrap().body, hidden);
    assert_eq!(h.app.hud_notice.as_ref().unwrap().body, hidden);
    assert_eq!(h.app.history[0].body, hidden);
    assert_eq!(h.app.alerts[1].body, "Public preview");
    assert_eq!(h.app.history[1].body, "Internal reminder");
    assert_eq!(h.app.alerts.back().unwrap().body, taskbar.body);
    assert_eq!(h.app.pending_messengers, [unread]);
    h.frame(vec![]);
    assert!(h.app.notice.is_some(), "在当前通知过期前核对主岛绘制");
    assert!(h.shapes.iter().all(|shape| !matches!(&shape.shape, egui::Shape::Text(text)
        if text.galley.text().to_ascii_lowercase().contains("secret"))), "收紧隐私后的主岛文字不能包含当前、排队、HUD 或历史中的秘密正文");
    h.app.set_notification_app_hide_preview("private.app", false);
    assert_eq!(h.app.notice.as_ref().unwrap().body, hidden, "旧正文不能恢复");
    h.app.settings.notification_preview = false;
    h.app.tick_alerts();
    assert_eq!(h.app.alerts[1].body, hidden, "全局关闭继续覆盖所有应用");
    assert_eq!(h.app.history[0].body, hidden);
    assert_eq!(h.app.alerts.back().unwrap().body, taskbar.body);
    h.app.settings.notification_preview = true;
    h.app.tick_alerts();
    assert_eq!(h.app.alerts[1].body, hidden);
    receive(&mut h, "private.app", "Fresh preview after opt-in");
    assert_eq!(h.app.alerts.back().unwrap().body, "Fresh preview after opt-in");
}

struct NotificationSettings {
    output: std::sync::Arc<Mutex<Option<egui::FullOutput>>>,
    events: std::sync::Arc<Mutex<Vec<egui::Event>>>,
    raster: std::cell::RefCell<crate::preview_raster::Raster>,
}
impl NotificationSettings {
    fn open(h: &mut H) -> Self {
        h.app.open_settings();
        h.app.settings_tab = 6;
        h.ctx.set_embed_viewports(false);
        h.ctx.style_mut(|style| style.animation_time = 0.0);
        let output = std::sync::Arc::new(Mutex::new(None));
        let capture = output.clone();
        let events = std::sync::Arc::new(Mutex::new(Vec::new()));
        let input = events.clone();
        egui::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
            let id = viewport.ids.this;
            let raw = egui::RawInput {
                viewport_id: id,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(600.0, 1100.0))),
                viewports: std::iter::once((id, egui::ViewportInfo::default())).collect(),
                events: std::mem::take(&mut *input.lock().unwrap()),
                ..Default::default()
            };
            *capture.lock().unwrap() = Some(ctx.run(raw, |ctx| (viewport.viewport_ui_cb)(ctx)));
        });
        Self { output, events, raster: std::cell::RefCell::new(crate::preview_raster::Raster::new(600, 1100)) }
    }
    fn frame(&self, h: &mut H) -> egui::FullOutput {
        let root = h.ctx.run(Default::default(), |ctx| h.app.settings_ui(ctx, false));
        let child = self.output.lock().unwrap().take().unwrap();
        let mut raster = self.raster.borrow_mut();
        raster.update_textures(&root.textures_delta);
        raster.update_textures(&child.textures_delta);
        child
    }
    fn preview(&self, h: &H, frame: &egui::FullOutput, english: bool) {
        let Some(dir) = std::env::var_os("DAOZAI_PREVIEW_DIR") else { return; };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut raster = self.raster.borrow_mut();
        raster.buf.fill([0.10, 0.10, 0.11, 1.0]);
        raster.draw(&h.ctx.tessellate(frame.shapes.clone(), frame.pixels_per_point), frame.pixels_per_point);
        let mut rgba = Vec::new();
        raster.to_rgba8(&mut rgba);
        image::save_buffer(dir.join(if english { "notification-privacy-en.png" } else { "notification-privacy-cn.png" }),
            &rgba, 600, 1100, image::ColorType::Rgba8).unwrap();
    }
    fn click(&self, h: &mut H, pos: Pos2) -> egui::FullOutput {
        for pressed in [true, false] {
            *self.events.lock().unwrap() = vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE },
            ];
            let _ = self.frame(h);
        }
        self.frame(h)
    }
}
fn text_rect(frame: &egui::FullOutput, text: &str) -> Rect {
    frame.shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(t) if t.galley.text() == text && shape.clip_rect.contains_rect(t.visual_bounding_rect()) => Some(t.visual_bounding_rect()),
        _ => None,
    }).unwrap_or_else(|| panic!("设置应显示完整文案: {text}"))
}
fn text_in_row(frame: &egui::FullOutput, name: &str, text: &str) -> Pos2 {
    let row = text_rect(frame, name);
    frame.shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(t) if t.galley.text() == text && (t.visual_bounding_rect().center().y - row.center().y).abs() < 3.0
            && shape.clip_rect.contains_rect(t.visual_bounding_rect()) => Some(t.visual_bounding_rect().center()),
        _ => None,
    }).unwrap_or_else(|| panic!("{name} 应显示操作: {text}"))
}

#[test]
fn notification_privacy_real_settings_clicks_keep_reception_independent_and_redact_immediately() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for english in [false, true] {
        let mut h = H::new();
        h.app.settings.language = if english { crate::locale::Language::English } else { crate::locale::Language::Chinese };
        crate::locale::set(h.app.settings.language);
        h.app.settings.read_notifications = true;
        h.app.settings.notification_preview = true;
        h.app.notification_apps.observe("private.app", "Private App");
        h.app.notification_apps.observe("public.app", "Public App");
        h.app.notification_apps.items[0].2 = false;
        h.app.notice = Some(external("private.app", "Current private message"));
        h.app.alerts.push_back(external("private.app", "Queued private message"));
        h.app.history.push_back(external("private.app", "Historical private message"));
        let settings = NotificationSettings::open(&mut h);
        let _ = settings.frame(&mut h);
        let frame = settings.frame(&mut h);
        let header = if english { "App Reception & Privacy (1 of 2 enabled)" } else { "应用接收与隐私（已开 1 / 共 2）" };
        let _ = settings.click(&mut h, text_rect(&frame, header).center());
        let _ = settings.frame(&mut h);
        let frame = settings.frame(&mut h);
        let use_global = if english { "Use Global" } else { "跟随全局" };
        // Reach the app rows using the actual scrollbar, retaining the 600px width.
        let start=Pos2::new(577.0,900.0);let end=Pos2::new(577.0,1082.0);
        for event in [
            egui::Event::PointerMoved(start),
            egui::Event::PointerButton{pos:start,button:egui::PointerButton::Primary,pressed:true,modifiers:Default::default()},
            egui::Event::PointerMoved(end),
            egui::Event::PointerButton{pos:end,button:egui::PointerButton::Primary,pressed:false,modifiers:Default::default()},
        ] {
            *settings.events.lock().unwrap()=vec![event];
            let _=settings.frame(&mut h);
        }
        for _ in 0..4 {let _=settings.frame(&mut h);}
        let frame=settings.frame(&mut h);
        let frame = settings.click(&mut h, text_in_row(&frame, "Private App", use_global));
        assert!(h.app.notification_apps.hide_preview("private.app"));
        assert!(!h.app.notification_apps.items[0].2, "点击隐私不能开启接收");
        let hidden = if english { "New notification · Preview hidden" } else { "收到新通知 · 内容已隐藏" };
        assert_eq!(h.app.notice.as_ref().unwrap().body, hidden, "设置点击结束时立即清除当前正文，无须等待主岛 tick");
        assert_eq!(h.app.alerts[0].body, hidden);
        assert_eq!(h.app.history[0].body, hidden);
        settings.preview(&h, &frame, english);
        let receive = if english { "Receive" } else { "接收" };
        let frame = settings.click(&mut h, text_in_row(&frame, "Public App", receive));
        assert!(!h.app.notification_apps.items[1].2);
        assert!(!h.app.notification_apps.hide_preview("public.app"));
        let hide = if english { "Hide Preview" } else { "隐藏正文" };
        let _ = settings.click(&mut h, text_in_row(&frame, "Private App", hide));
        assert!(!h.app.notification_apps.hide_preview("private.app"));
        assert!(!h.app.notification_apps.items[0].2);
        assert_eq!(h.app.notice.as_ref().unwrap().body, hidden, "恢复全局偏好也不能找回旧正文");
        let saved = crate::model::NotificationApps::load();
        assert_eq!(saved.items, h.app.notification_apps.items);
        assert!(!saved.hide_preview("private.app"));
        // 同一设置页中的全局开关也应当在点击完成时清除所有已有正文。
        h.app.notice = Some(external("public.app", "Current public message"));
        h.app.alerts.push_back(external("public.app", "Queued public message"));
        h.app.history.push_back(external("public.app", "Historical public message"));
        let frame = settings.frame(&mut h);
        let label = text_rect(&frame, if english { "Show Notification Text" } else { "显示通知正文" });
        let toggle = frame.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) if (rect.rect.width() - 34.0).abs() < 0.01 && (rect.rect.height() - 20.0).abs() < 0.01
                && rect.rect.center().y >= label.top() && rect.rect.center().y < label.bottom() + 60.0 => Some(rect.rect.center()),
            _ => None,
        }).expect("全局正文开关应可点击");
        let _ = settings.click(&mut h, toggle);
        assert!(!h.app.settings.notification_preview);
        assert!(!crate::model::Settings::load().notification_preview);
        assert_eq!(h.app.notice.as_ref().unwrap().body, hidden);
        assert!(h.app.alerts.iter().all(|alert| alert.body == hidden));
        assert!(h.app.history.iter().all(|alert| alert.body == hidden));
    }
    crate::locale::set(crate::locale::Language::Chinese);
}
