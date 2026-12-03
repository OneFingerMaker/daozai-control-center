//! Real island controls exercise records without dismissing the original source.
use super::{ENV_LOCK, H};
use crate::{
    app::{Cmd, WEATHER_PAGE},
    extras::{Alert, AlertSource},
    notification_center::{SourceKey, TransientCode},
    system_controls::View,
};
use eframe::egui::{self, Id};

fn harness(english: bool) -> H {
    let mut h = H::new();
    h.app.settings.pet = false;
    h.app.settings.language = if english { crate::locale::Language::English } else { crate::locale::Language::Chinese };
    crate::locale::set(h.app.settings.language);
    if h.app.market.automatic() { h.app.market.toggle_automatic(); }
    h.app.alerts.clear();
    h.app.notice = None;
    h.app.notification_center.clear();
    h
}

fn alert(source: AlertSource, title: &str, body: &str) -> Alert {
    Alert {
        notice_id: 0, source, title: title.into(), body: body.into(), page: WEATHER_PAGE,
        at: 0.0, duration: 4.5, bluetooth: None, meeting: None, unread: None,
    }
}

fn settle(h: &mut H) { h.hover(H::local(200.0, 60.0), 0.8); }

fn response(h: &H, id: impl std::hash::Hash) -> egui::Response {
    h.ctx.read_response(Id::new(("card", true, id))).expect("notification control must be visible")
}

fn control(h: &mut H, id: impl std::hash::Hash) {
    let response = response(h, id);
    assert!(response.interact_rect.is_positive());
    assert!(h.hit.contains_rect(response.interact_rect), "notification controls stay in native input bounds");
    h.click(response.interact_rect.center());
    h.frame(vec![]);
}

fn has_text(h: &H, text: &str) -> bool {
    h.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(value) if value.galley.text().contains(text)))
}

fn source_response(h: &H) -> egui::Response {
    h.ctx.read_response(Id::new(("notification-filter-ui", true)).with(Id::new(("notification-source", true))))
        .expect("source selector must be visible")
}

fn key(key: egui::Key, pressed: bool) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() }
}

#[cfg(feature = "sdk-js")]
#[test]
fn notification_center_and_shortcut_plugin_fit_native_bounds_in_every_dock() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    for dock in crate::model::Dock::ALL {
        let mut h = harness(false);
        h.app.settings.dock = dock;
        h.app.settings.island_shape = crate::model::IslandShape::Pill;
        h.app.settings.hide_page_arrows = false;
        h.app.settings.show_page_shortcuts = true;
        h.app.settings.visible_pages.fill(false);
        let pages = [crate::app::MUSIC_PAGE, WEATHER_PAGE, crate::app::CONTROL_CENTER_PAGE];
        for page in pages { h.app.settings.visible_pages[page] = true; }
        super::install_page_shortcuts_fixture(&mut h);
        h.app.plugins.enable(super::SHORTCUT_FIXTURE_ID, true).unwrap();
        for index in 0..5 {
            h.app.notification_center.record(&alert(AlertSource::Internal, &format!("通知记录 {index}"), "完整通知正文"), h.t, None);
        }
        let last_row = h.app.notification_center.entries[2].id;
        h.app.open_notification_center();
        assert_eq!(h.app.expanded_height(), crate::notification_center_ui::HEIGHT + 24.0);
        for _ in 0..100 { super::frame_control_draw(&mut h, None, vec![]); }
        let size = if dock.is_side() { egui::vec2(crate::side_dock::SIDE_W, crate::side_dock::SIDE_H) }
            else { egui::vec2(crate::app::WIN_W, crate::app::WIN_H) };
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        let check = |h: &H, response: egui::Response| {
            assert!(response.interact_rect.width() >= 20.0 && response.interact_rect.height() >= 20.0, "{dock:?}: complete controls must be visible");
            assert!(window.contains_rect(response.rect), "{dock:?}: control escaped the native viewport: {:?}", response.rect);
            assert!(h.hit.expand(0.5).contains_rect(response.interact_rect), "{dock:?}: control escaped native input bounds");
            assert!(h.region.expand(0.5).contains_rect(response.interact_rect), "{dock:?}: control escaped the native region");
        };
        for id in ["control-center-back", "notification-previous", "notification-next", "nav-l", "nav-r", "page-switcher"] {
            check(&h, response(&h, id));
        }
        check(&h, source_response(&h));
        check(&h, response(&h, ("notification-row", last_row)));
        check(&h, response(&h, ("notification-details", last_row)));
        for page in pages { check(&h, response(&h, ("page-shortcut", page))); }
        for shape in &h.shapes {
            if let egui::Shape::Text(text) = &shape.shape {
                if !text.galley.text().is_empty() && text.opacity_factor > 0.99 && text.fallback_color.a() > 0 {
                    assert!(shape.clip_rect.expand(1.0).contains_rect(text.visual_bounding_rect()), "{dock:?}: list text was clipped: {}", text.galley.text());
                }
            }
        }
        h.app.notification_center.selected = Some(last_row);
        super::frame_control_draw(&mut h, None, vec![]);
        for id in ["control-center-back", "notification-list", "nav-l", "nav-r", "page-switcher"] { check(&h, response(&h, id)); }
        for action in ["notification-copy", "notification-view", "notification-delete", "notification-detail-read"] {
            check(&h, response(&h, (action, last_row)));
        }
        for page in pages { check(&h, response(&h, ("page-shortcut", page))); }
        for shape in &h.shapes {
            if let egui::Shape::Text(text) = &shape.shape {
                if !text.galley.text().is_empty() && text.opacity_factor > 0.99 && text.fallback_color.a() > 0 {
                    assert!(shape.clip_rect.expand(1.0).contains_rect(text.visual_bounding_rect()), "{dock:?}: detail text was clipped: {}", text.galley.text());
                }
            }
        }
    }
}

#[test]
fn notification_center_long_source_selector_stays_inside_its_button_in_every_dock() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    for english in [false, true] {
        for dock in crate::model::Dock::ALL {
            let mut h = harness(english);
            h.app.settings.dock = dock;
            let app_id = "example.long.application";
            h.app.notification_center.record(&alert(AlertSource::External(app_id.into()),
                "一个很长的应用来源名称 Long application source with enough detail to require truncation", "Complete source stays in the hover text"), h.t, None);
            h.app.notification_center.set_filter(Some(SourceKey::App(app_id.into())));
            h.app.open_notification_center();
            for _ in 0..90 { super::frame_control_draw(&mut h, None, vec![]); }
            let response = source_response(&h);
            let prefix = if english { "Source: " } else { "来源：" };
            let (shape, text) = h.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text().starts_with(prefix) => Some((shape, text)),
                _ => None,
            }).expect("the selected source label must remain visible");
            let bounds = text.visual_bounding_rect();
            assert!(response.interact_rect.expand(1.0).contains_rect(bounds), "{dock:?}/{english}: source label escaped its selector");
            assert!(shape.clip_rect.expand(1.0).contains_rect(bounds), "{dock:?}/{english}: source label was clipped by the island");
            assert_eq!(text.galley.rows.len(), 1, "long source labels stay on one line");
        }
    }
    crate::locale::set(crate::locale::Language::Chinese);
}

#[test]
fn notification_center_source_popup_and_detail_consume_escape_without_leaving_the_island() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = harness(true);
    let id = h.app.notification_center.record(&alert(AlertSource::Internal, "Reminder", "Read the complete reminder"), h.t, None);
    h.app.open_notification_center();
    settle(&mut h);
    h.click(source_response(&h).interact_rect.center());
    h.frame(vec![]);
    assert!(h.ctx.memory(|memory| memory.any_popup_open()));
    let page = h.app.page();
    h.frame(vec![key(egui::Key::ArrowRight, true)]);
    h.frame(vec![key(egui::Key::ArrowRight, false)]);
    assert_eq!(h.app.page(), page, "source popup arrows must not switch island pages");
    assert_eq!(h.app.controls.view, View::Notifications);
    h.frame(vec![key(egui::Key::Escape, true)]);
    h.frame(vec![key(egui::Key::Escape, false)]);
    assert!(!h.ctx.memory(|memory| memory.any_popup_open()));
    assert!(h.app.open, "Escape closes the source popup first");
    control(&mut h, ("notification-details", id));
    h.frame(vec![egui::Event::Ime(egui::ImeEvent::Enabled), key(egui::Key::Escape, true)]);
    assert_eq!(h.app.notification_center.selected, Some(id), "IME retains its Escape key");
    h.frame(vec![egui::Event::Ime(egui::ImeEvent::Disabled), key(egui::Key::Escape, false)]);
    h.frame(vec![key(egui::Key::Escape, true)]);
    h.frame(vec![key(egui::Key::Escape, false)]);
    assert!(h.app.notification_center.selected.is_none());
    assert!(h.app.open, "Escape returns from detail to its list without collapsing the island");
    assert_eq!(h.app.controls.view, View::Notifications);
    crate::locale::set(crate::locale::Language::Chinese);
}

#[test]
fn notification_center_entry_keeps_existing_tools_and_returns_through_the_workbench() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    for english in [false, true] {
        let mut h = harness(english);
        h.app.settings.page_order.rotate_left(2);
        h.app.show_page(WEATHER_PAGE);
        let order = h.app.settings.page_order;
        let visible = h.app.settings.visible_pages;
        h.app.show_workbench();
        settle(&mut h);
        control(&mut h, "island-extras-entry");
        settle(&mut h);
        for id in ["extras-interaction", "extras-clipboard", "extras-market", "extras-notifications"] {
            response(&h, id);
        }
        control(&mut h, "extras-notifications");
        settle(&mut h);
        assert_eq!(h.app.controls.view, View::Notifications);
        assert!(has_text(&h, if english { "Alerts" } else { "通知中心" }));
        let title = h.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(value) if value.galley.text() == if english { "Alerts" } else { "通知中心" } => Some(value.visual_bounding_rect()),
            _ => None,
        }).unwrap();
        for shape in &h.shapes {
            if let egui::Shape::Text(text) = &shape.shape {
                if matches!(text.galley.text(), "10月28日 周三" | "09:41") {
                    assert!(!title.intersects(text.visual_bounding_rect()), "notification title leaves the date and time visible");
                }
            }
        }
        super::image_task_ui_tests::optional_preview(&h, if english { "notification-center-empty-en" } else { "notification-center-empty-cn" }, None);
        control(&mut h, "control-center-back");
        assert_eq!(h.app.controls.view, View::Extras);
        control(&mut h, "control-center-back");
        assert_eq!(h.app.controls.view, View::Workbench);
        control(&mut h, "control-center-back");
        assert!(!h.app.control_center_open);
        assert_eq!(h.app.page(), WEATHER_PAGE);
        assert_eq!(h.app.settings.page_order, order);
        assert_eq!(h.app.settings.visible_pages, visible);
    }
    crate::locale::set(crate::locale::Language::Chinese);
}

#[test]
fn notification_center_filters_pages_marks_reads_and_only_deletes_its_own_records() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = harness(true);
    let original = alert(AlertSource::Internal, "Existing source reminder", "Keep the original queue");
    h.app.alerts.push_back(original.clone());
    for index in 0..5 {
        h.app.notification_center.record(&alert(AlertSource::Internal, &format!("Reminder {index}"), "Read the full reminder"), h.t, None);
    }
    let mail = h.app.notification_center.record(&alert(AlertSource::MailCode("account".into(), 7), "新邮件", "Mailbox record"), h.t, None);
    h.app.open_notification_center();
    settle(&mut h);
    control(&mut h, "notification-next");
    assert_eq!(h.app.notification_center.first, 3);
    h.click_text("Source: All sources");
    h.frame(vec![]);
    h.click_text("Mail (1)");
    h.frame(vec![]);
    assert_eq!(h.app.notification_center.filter, Some(SourceKey::Mail));
    assert_eq!(h.app.notification_center.first, 0);
    assert!(has_text(&h, "Mailbox record"));
    assert!(!has_text(&h, "Reminder 0"));
    control(&mut h, ("notification-read", mail));
    assert!(h.app.notification_center.find(mail).unwrap().read);
    control(&mut h, ("notification-details", mail));
    assert_eq!(h.app.notification_center.selected, Some(mail));
    control(&mut h, ("notification-delete", mail));
    assert!(h.app.notification_center.find(mail).is_none());
    assert_eq!(h.app.notification_center.entries.len(), 5);
    assert!(h.app.alerts.iter().chain(h.app.notice.iter()).any(|entry| entry.title == original.title && entry.body == original.body), "record deletion must leave source alerts intact");
    h.frame(vec![]);
    control(&mut h, "notification-clear");
    assert!(h.app.notification_center.entries.is_empty());
    assert!(has_text(&h, "No notification records"));
    assert!(has_text(&h, "1 / 1"));
    assert!(h.app.pending_messengers.is_empty());
    crate::locale::set(crate::locale::Language::Chinese);
}

#[test]
fn notification_center_code_detail_is_masked_scrolls_and_emits_only_an_id() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = harness(true);
    h.app.settings.notifications = true;
    h.app.settings.read_notifications = true;
    h.app.settings.notification_preview = true;
    let app_id = "example.long.application";
    h.app.notification_apps.observe(app_id, "Example app");
    let title = "An application with a very long source name that stays readable in the detail tooltip";
    let body = format!("验证码 482761。\n{}\nEnd of complete notification.", "This notification retains its complete wrapped body.\n".repeat(16));
    let id = h.app.notification_center.record(&alert(AlertSource::External(app_id.into()), title, &body), h.t,
        Some(TransientCode::new("482761".into(), h.t, Some(60))));
    h.app.open_notification_center();
    settle(&mut h);
    h.cmds.clear();
    control(&mut h, ("notification-row-copy", id));
    assert!(h.cmds.contains(&Cmd::CopyNotificationCode(id)), "the list must offer code copy in one click");
    assert!(!format!("{:?}", h.cmds).contains("482761"));
    assert!(h.app.notification_center.selected.is_none(), "copying directly from the list must not require opening details");
    control(&mut h, ("notification-details", id));
    h.frame(vec![]);
    assert!(!has_text(&h, "482761"), "all painted text, including hover text, must mask the secret");
    assert!(has_text(&h, "Copy code"));
    assert!(!h.app.notification_item_actionable(id), "an arbitrary external app is not an executable route");
    h.cmds.clear();
    control(&mut h, ("notification-view", id));
    assert!(h.cmds.is_empty());
    control(&mut h, ("notification-copy", id));
    assert!(h.cmds.contains(&Cmd::CopyNotificationCode(id)));
    assert!(!format!("{:?}", h.cmds).contains("482761"));
    let body_point = H::local(190.0, 215.0);
    h.cursor = Some(body_point);
    // Env.cursor alone does not move egui's pointer; wheel targeting uses the input event.
    h.frame(vec![egui::Event::PointerMoved(body_point)]);
    h.wheel(-3000.0);
    h.frame(vec![]);
    assert!(h.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(value)
        if value.galley.text().contains("End of complete notification.")
            && shape.clip_rect.contains(value.visual_bounding_rect().center_bottom()))), "long bodies can be scrolled to their final line");
    super::image_task_ui_tests::optional_preview(&h, "notification-center-detail-en", None);
    control(&mut h, "control-center-back");
    assert!(h.app.notification_center.selected.is_none());
    assert_eq!(h.app.controls.view, View::Notifications);
    h.t = 61.0;
    h.frame(vec![]);
    control(&mut h, ("notification-details", id));
    h.cmds.clear();
    control(&mut h, ("notification-copy", id));
    assert!(h.cmds.is_empty(), "expiry disables copy without deleting the record");
    assert!(h.app.notification_center.find(id).is_some());
    assert!(!has_text(&h, "482761"));
    crate::locale::set(crate::locale::Language::Chinese);
}

#[test]
fn notification_center_read_press_does_not_follow_a_new_row_and_quiet_preserves_records() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = harness(false);
    let old = h.app.notification_center.record(&alert(AlertSource::Internal, "旧记录", "旧记录正文"), h.t, None);
    h.app.open_notification_center();
    settle(&mut h);
    let point = response(&h, ("notification-read", old)).interact_rect.center();
    h.cursor = Some(point);
    h.frame(vec![egui::Event::PointerMoved(point)]);
    h.frame(vec![egui::Event::PointerButton { pos: point, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
    let new = h.app.notification_center.record(&alert(AlertSource::Internal, "新记录", "新记录正文"), h.t, None);
    h.frame(vec![egui::Event::PointerButton { pos: point, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
    assert!(!h.app.notification_center.find(old).unwrap().read);
    assert!(!h.app.notification_center.find(new).unwrap().read);
    h.frame(vec![]);
    control(&mut h, ("notification-read", old));
    assert!(h.app.notification_center.find(old).unwrap().read);
    control(&mut h, "notification-dnd");
    assert!(h.app.notification_center.dnd);
    assert_eq!(h.app.notification_center.entries.len(), 2);
    control(&mut h, "notification-dnd");
    assert!(!h.app.notification_center.dnd);
    assert_eq!(h.app.notification_center.entries.len(), 2);
    assert!(h.app.alerts.is_empty(), "turning Quiet off must not replay past records");
}
