use super::{ENV_LOCK, H};
use crate::{
    app::{Cmd, CALENDAR_PAGE, FOCUS_PAGE, QUOTA_PAGE, SHELF_PAGE, WEATHER_PAGE},
    image_task_ui::Tab,
    model::{Dock, Skin},
    system_capture::{Kind, Mode, Tool},
    system_controls::View,
};
use eframe::egui::{self, Id};

fn click_control(h: &mut H, id: &str) {
    let response = h
        .ctx
        .read_response(Id::new(("card", true, id)))
        .unwrap_or_else(|| panic!("missing visible workbench control {id}"));
    assert!(response.interact_rect.width() > 15.0);
    assert!(response.interact_rect.height() > 15.0);
    h.click(response.interact_rect.center());
    h.frame(vec![]);
}

fn open_workbench(h: &mut H) {
    h.app.settings.pet = false;
    h.app.show_workbench();
    h.hover(H::local(200.0, 60.0), 0.8);
    assert!(h.app.control_center_open);
    assert_eq!(h.app.controls.view, View::Workbench);
}

#[test]
fn workbench_image_and_task_routes_return_without_changing_original_navigation() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = H::new();
    h.app.settings.page_order.rotate_left(3);
    h.app.show_page(WEATHER_PAGE);
    let page_order = h.app.settings.page_order;
    let visible_pages = h.app.settings.visible_pages;
    for (entry, expected_tab) in [
        ("workbench-images", Tab::Editor),
        ("workbench-tasks", Tab::Tasks),
    ] {
        open_workbench(&mut h);
        if entry == "workbench-images" {
            super::image_task_ui_tests::optional_preview(&h, "workbench-home", None);
        }
        click_control(&mut h, entry);
        assert_eq!(h.app.controls.view, View::Images);
        assert!(h.app.image_tools.tab == expected_tab);
        assert_eq!(h.app.page(), WEATHER_PAGE);
        click_control(&mut h, "control-center-back");
        assert!(h.app.control_center_open);
        assert_eq!(h.app.controls.view, View::Workbench);
        click_control(&mut h, "control-center-back");
        assert!(!h.app.control_center_open);
        assert!(!h.app.workbench_return);
        assert_eq!(h.app.page(), WEATHER_PAGE);
    }
    assert_eq!(h.app.settings.page_order, page_order);
    assert_eq!(h.app.settings.visible_pages, visible_pages);
}

#[test]
fn workbench_system_route_keeps_existing_subpages_and_back_sequence() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = H::new();
    h.app.show_page(WEATHER_PAGE);
    open_workbench(&mut h);
    click_control(&mut h, "workbench-system-controls");
    assert_eq!(h.app.controls.view, View::Home);
    click_control(&mut h, "control-image-tools");
    assert_eq!(h.app.controls.view, View::Images);
    click_control(&mut h, "control-center-back");
    assert_eq!(
        h.app.controls.view,
        View::Home,
        "back returns to the direct source"
    );
    h.app.capture_tool_file(Kind::Screenshot, Ok(None), h.t);
    assert_eq!(h.app.controls.view, View::CaptureTools);
    assert!(
        h.app.workbench_return,
        "the file picker preserves the workbench ancestor"
    );
    h.frame(vec![]);
    click_control(&mut h, "control-center-back");
    assert_eq!(h.app.controls.view, View::Home);
    click_control(&mut h, "control-center-memory");
    assert_eq!(h.app.controls.view, View::Memory);
    click_control(&mut h, "control-memory-system");
    assert_eq!(h.app.controls.view, View::SystemMemory);
    for view in [View::Memory, View::Home, View::Workbench] {
        click_control(&mut h, "control-center-back");
        assert_eq!(h.app.controls.view, view);
        assert!(h.app.control_center_open);
    }
    click_control(&mut h, "control-center-back");
    assert!(!h.app.control_center_open);
    assert_eq!(h.app.page(), WEATHER_PAGE);

    // Existing direct control-center callers retain their one-step return.
    h.app.show_control_center();
    h.hover(H::local(200.0, 60.0), 0.5);
    click_control(&mut h, "control-center-back");
    assert!(!h.app.control_center_open);
    assert_eq!(h.app.page(), WEATHER_PAGE);
}

#[test]
fn workbench_capture_buttons_dispatch_existing_commands_and_keep_tool_preferences() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = H::new();
    h.app.settings.screenshot_tool = Tool {
        mode: Mode::Shortcut,
        shortcut: "Ctrl+Alt+A".into(),
        ..Default::default()
    };
    h.app.settings.recording_tool = Tool {
        mode: Mode::Program,
        program: "C:\\Tools\\Recorder.exe".into(),
        arguments: "--start-recording".into(),
        ..Default::default()
    };
    let screenshot = h.app.settings.screenshot_tool.clone();
    let recording = h.app.settings.recording_tool.clone();
    open_workbench(&mut h);
    for (id, kind) in [
        ("workbench-screenshot", Kind::Screenshot),
        ("workbench-recording", Kind::Recording),
    ] {
        h.cmds.clear();
        click_control(&mut h, id);
        assert_eq!(
            h.cmds
                .iter()
                .filter(|command| matches!(command, Cmd::SystemCapture(_)))
                .collect::<Vec<_>>(),
            vec![&Cmd::SystemCapture(kind)]
        );
        assert_eq!(h.app.controls.view, View::Workbench);
        assert_eq!(h.app.settings.screenshot_tool, screenshot);
        assert_eq!(h.app.settings.recording_tool, recording);
    }
}

#[test]
fn workbench_shortcuts_respect_module_switches_and_return_source() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    for (id, target) in [
        ("workbench-developer", QUOTA_PAGE),
        ("workbench-focus", FOCUS_PAGE),
        ("workbench-shelf", SHELF_PAGE),
        ("workbench-calendar", CALENDAR_PAGE),
    ] {
        for enabled in [true, false] {
            let mut h = H::new();
            h.app.settings.visible_pages[target] = enabled;
            h.app.show_page(WEATHER_PAGE);
            open_workbench(&mut h);
            h.cmds.clear();
            click_control(&mut h, id);
            if enabled {
                assert_eq!(h.app.page(), target, "enabled shortcut {id}");
                assert!(!h.app.control_center_open);
                assert!(!h.app.workbench_return);
            } else {
                assert_eq!(h.app.page(), WEATHER_PAGE, "disabled shortcut {id}");
                assert!(h.app.control_center_open);
                assert_eq!(h.app.controls.view, View::Workbench);
                assert!(
                    h.shapes.iter().any(|shape| matches!(&shape.shape,
                        egui::Shape::Text(text) if text.galley.text().contains("请在设置")
                    )),
                    "disabled shortcut {id} must explain how to enable it"
                );
                assert!(
                    h.cmds.is_empty(),
                    "disabled shortcut {id} must not dispatch an action"
                );
            }
        }
    }
}

#[test]
fn workbench_primary_controls_remain_visible_in_light_and_dark_skins_on_all_docks() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    for skin in [Skin::Classic, Skin::GlassLight] {
        for dock in Dock::ALL {
            let mut h = H::new();
            h.app.settings.skin = skin;
            h.app.settings.dock = dock;
            h.app.settings.pet = false;
            h.app.show_workbench();
            for _ in 0..90 {
                super::frame_control_draw(&mut h, None, vec![]);
            }
            for id in [
                "workbench-images",
                "workbench-screenshot",
                "workbench-recording",
                "workbench-system-controls",
                "workbench-tasks",
                "workbench-developer",
                "workbench-focus",
                "workbench-shelf",
                "workbench-calendar",
            ] {
                let response = h
                    .ctx
                    .read_response(Id::new(("card", true, id)))
                    .unwrap_or_else(|| panic!("{skin:?}/{dock:?}/{id} missing"));
                assert!(
                    response.interact_rect.width() > 40.0 && response.interact_rect.height() > 30.0,
                    "{skin:?}/{dock:?}/{id} clipped: {:?}",
                    response.interact_rect
                );
                assert!(
                    response
                        .interact_rect
                        .contains_rect(response.rect.shrink(1.0)),
                    "{skin:?}/{dock:?}/{id} must be fully actionable"
                );
            }
        }
    }
}
