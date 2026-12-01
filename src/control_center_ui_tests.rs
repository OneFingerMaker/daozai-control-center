use super::{H, ENV_LOCK};
use crate::{app::Cmd, model::{Settings, Skin}, system_capture::Kind};

#[test]
fn control_center_preserves_original_pages_and_returns_to_them() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.show_page(crate::app::WEATHER_PAGE);
    let order = h.app.settings.page_order;
    let enabled = h.app.settings.visible_pages;
    h.app.show_control_center();
    h.hover(H::local(150.0, 60.0), 1.0);
    assert!(h.app.control_center_open);
    assert_eq!(h.app.page(), crate::app::WEATHER_PAGE);
    assert_eq!(h.app.settings.page_order, order);
    assert_eq!(h.app.settings.visible_pages, enabled);
    h.click(H::local(21.0, 18.0));
    assert!(!h.app.control_center_open);
    assert_eq!(h.app.page(), crate::app::WEATHER_PAGE);

    // 唯一启用的原页面仍可进入控制中心，也可通过导航回到原页面。
    h.app.settings.visible_pages.fill(false);
    h.app.settings.visible_pages[crate::app::WEATHER_PAGE] = true;
    h.hover(H::local(150.0, 60.0), 0.7);
    let shortcut = h.ctx.read_response(eframe::egui::Id::new(("card", true, "control-center-shortcut"))).unwrap().rect.center();
    h.click(shortcut);
    assert!(h.app.control_center_open);
    h.app.go(crate::app::WEATHER_PAGE, 1.0);
    assert!(!h.app.control_center_open);
}

#[test]
fn control_center_routes_both_capture_buttons_without_changing_user_settings() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for skin in Skin::ALL {
        let mut h = H::new();
        h.app.settings.skin = skin;
        h.app.show_control_center();
        h.hover(H::local(150.0, 60.0), 1.0);
        for (x, kind) in [(100.0, Kind::Screenshot), (280.0, Kind::Recording)] {
            h.cmds.clear();
            h.click(H::local(x, 126.0));
            assert!(h.cmds.contains(&Cmd::SystemCapture(kind)), "{skin:?}: {kind:?}, open={} center={} hit={:?} cmds={:?} button={:?}", h.app.open, h.app.control_center_open, h.hit, h.cmds, h.ctx.read_response(eframe::egui::Id::new(("card", true, "control-center-screenshot"))));
            assert!(!h.app.settings.exclude_from_capture, "启动按钮不悄悄改用户的截图排除设置");
        }
        h.click(H::local(200.0, 181.0));
        assert_eq!(h.app.capture_exclusion_request, Some(true));
        assert!(!Settings::load().exclude_from_capture, "窗口确认排除成功后才保存设置");
    }
}

#[test]
fn control_center_volume_click_drag_wheel_and_mute_target_system_audio() {
    use eframe::egui::{Event, PointerButton};
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.volume = Some((40, false));
    h.app.volume_ui = Some((40, false));
    h.app.show_control_center();
    h.hover(H::local(150.0, 60.0), 1.0);
    h.click(H::local(87.0 + 239.0 * 0.5, 79.0));
    assert!(h.cmds.contains(&Cmd::SetVolume(50)));
    h.cmds.clear();
    h.hover(H::local(200.0, 79.0), 0.1);
    h.wheel(120.0);
    assert!(h.app.control_center_open, "音量滚轮不能翻走当前面板");
    assert!(h.cmds.contains(&Cmd::SetVolume(54)));
    h.click(H::local(58.0, 79.0));
    assert!(h.cmds.contains(&Cmd::ToggleMute));
    assert_eq!(h.app.volume_ui, Some((54, true)));

    let start = H::local(200.0, 79.0);
    h.cursor = Some(start);
    h.frame(vec![Event::PointerMoved(start), Event::PointerButton {pos:start, button:PointerButton::Primary, pressed:true, modifiers:Default::default()}]);
    let end = H::local(87.0 + 239.0 * 0.8, 79.0);
    h.cursor = Some(end);
    h.frame(vec![Event::PointerMoved(end)]);
    h.frame(vec![Event::PointerButton {pos:end, button:PointerButton::Primary, pressed:false, modifiers:Default::default()}]);
    assert_eq!(h.app.volume_ui, Some((80, false)));
    assert!(h.cmds.contains(&Cmd::SetVolume(80)));
    assert!(!h.cmds.iter().any(|cmd| matches!(cmd, Cmd::MusicVolume(..) | Cmd::Media(..))));
}

#[test]
fn control_center_opens_without_hover_and_capture_failure_is_visible() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.show_control_center();
    for _ in 0..120 { h.frame(vec![]); }
    assert!(h.app.open);
    assert!(h.app.current_width() > crate::app::PW - 1.0);
    h.app.collapse_for_capture();
    for _ in 0..30 { h.frame(vec![]); }
    assert!(!h.app.open);
    h.app.capture_failed("截图工具未能启动");
    for _ in 0..60 { h.frame(vec![]); }
    assert!(h.app.open && h.app.control_center_open);
    assert!(h.shapes.iter().any(|s| matches!(&s.shape, eframe::egui::Shape::Text(t) if t.galley.text() == "截图工具未能启动")));
}

#[test]
fn control_center_scroll_does_not_change_the_covered_task_list() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.show_page(crate::app::TODO_PAGE);
    h.app.todos.items = (0..8).map(|i| crate::model::TodoItem::new(format!("任务 {i}"))).collect();
    h.app.todo_first = 2;
    h.app.show_control_center();
    h.hover(H::local(230.0, 120.0), 1.0);
    h.wheel(120.0);
    assert_eq!(h.app.todo_first, 2);
    assert!(!h.app.control_center_open, "音量以外的滚轮应继续用于页面导航");
}

#[test]
fn control_center_volume_drag_stays_open_outside_and_detects_unplugged_audio() {
    use eframe::egui::{Event, PointerButton, Pos2};
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.volume = Some((40, false));
    h.app.show_control_center();
    h.hover(H::local(200.0, 79.0), 4.5);
    let start = H::local(200.0, 79.0);
    h.frame(vec![Event::PointerButton {pos:start, button:PointerButton::Primary, pressed:true, modifiers:Default::default()}]);
    h.hover(Pos2::new(700.0, 350.0), 0.4);
    assert!(h.app.open && h.app.control_center_open);
    h.frame(vec![Event::PointerButton {pos:Pos2::new(700.0,350.0), button:PointerButton::Primary, pressed:false, modifiers:Default::default()}]);
    h.volume = None;
    h.hover(H::local(200.0, 79.0), 0.2);
    h.cmds.clear();
    h.click(H::local(58.0, 79.0));
    assert!(!h.cmds.iter().any(|cmd| matches!(cmd, Cmd::ToggleMute | Cmd::SetVolume(_))));
}

#[test]
fn control_center_capture_controls_fit_every_dock() {
    use eframe::egui::{Event, Id, PointerButton};
    use crate::model::Dock;
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for dock in Dock::ALL {
        let mut h = H::new();
        h.app.settings.dock = dock;
        h.app.show_control_center();
        for _ in 0..100 { super::frame_control_draw(&mut h, None, vec![]); }
        for id in ["control-center-screenshot", "control-center-recording", "control-center-back", "control-center-shortcut"] {
            let response = h.ctx.read_response(Id::new(("card", true, id))).unwrap_or_else(|| panic!("{dock:?}: missing {id}"));
            assert!(response.interact_rect.width() > 18.0 && response.interact_rect.height() > 14.0, "{dock:?}: {id} clipped");
        }
        let back = h.ctx.read_response(Id::new(("card", true, "control-center-back"))).unwrap().interact_rect.center();
        for pressed in [true, false] {
            super::frame_control_draw(&mut h, Some(back), vec![Event::PointerMoved(back), Event::PointerButton {pos:back, button:PointerButton::Primary, pressed, modifiers:Default::default()}]);
        }
        assert!(!h.app.control_center_open, "{dock:?}: back button must work");
    }
}

#[cfg(feature="sdk-js")]
#[test]
fn control_center_suspends_the_covered_plugins_keyboard_session() {
    use eframe::egui::{Event, Key, Modifiers};
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    let id = "example.keyboard-pages";
    h.app.plugins.install(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("spike/examples/keyboard-pages/plugin.json")).unwrap();
    h.app.plugins.enable(id, true).unwrap();
    h.app.show_status_page(id);
    h.hover(H::local(325.0,18.0), 0.8);
    h.click(H::local(325.0,18.0));
    assert!(h.cmds.contains(&Cmd::Focus));
    let plugin_page = h.app.page();
    h.app.show_control_center();
    assert!(!h.app.is_plugin_status_page());
    h.frame(vec![Event::Key {key:Key::Num2, physical_key:None, pressed:true, repeat:false, modifiers:Modifiers::NONE}]);
    for _ in 0..12 {h.frame(vec![]);}
    assert!(h.app.control_center_open);
    assert_eq!(h.app.page(), plugin_page);
    assert!(h.app.plugins.status_pages().any(|(plugin,_)| plugin == id), "覆盖面板不能卸载或停用原插件");
}

#[test]
fn control_center_without_audio_keeps_capture_available_and_renders_preview() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.show_control_center();
    h.hover(H::local(150.0, 60.0), 1.0);
    assert!(h.shapes.iter().any(|s| matches!(&s.shape, eframe::egui::Shape::Text(t) if t.galley.text() == "未检测到可用音频设备")));
    h.click(H::local(58.0, 79.0));
    assert!(!h.cmds.iter().any(|cmd| matches!(cmd, Cmd::ToggleMute | Cmd::SetVolume(_))));
    h.click(H::local(100.0, 126.0));
    assert!(h.cmds.contains(&Cmd::SystemCapture(Kind::Screenshot)));

    if let Some(destination) = std::env::var_os("DAOZAI_CONTROL_PREVIEW_DIR") {
        let destination = std::path::PathBuf::from(destination);
        std::fs::create_dir_all(&destination).unwrap();
        for skin in Skin::ALL {
            let mut h = H::new();
            h.app.settings.skin = skin;
            h.app.show_control_center();
            h.app.volume_ui = Some((64, false));
            let mut raster = super::feature_raster();
            super::shoot_feature(&mut h, &mut raster, &destination, &format!("control-center-{}", skin.key()), 60, Some(H::local(150.0, 60.0)), "2026-12-01");
        }
    }
}
