use super::{ENV_LOCK, H};
use crate::{
    app::{Cmd, CALENDAR_PAGE, CONTROL_CENTER_PAGE, QUOTA_PAGE, SHELF_PAGE, TODO_PAGE, WEATHER_PAGE},
    image_task_ui::{Row, Tab},
    image_tasks::{OutputFormat, OutputImage, Redaction, TaskResult, TaskStatus},
    model::{Dock, Skin},
    system_capture::{Kind, Mode, Tool},
    system_controls::View,
};
use eframe::egui::{self, Id};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

fn click_control(h: &mut H, id: impl std::hash::Hash) {
    let response = h
        .ctx
        .read_response(Id::new(("card", true, id)))
        .expect("missing visible workbench control");
    assert!(response.interact_rect.width() > 15.0);
    assert!(response.interact_rect.height() > 15.0);
    h.click(response.interact_rect.center());
    h.frame(vec![]);
}

fn output(name: &str) -> OutputImage {
    OutputImage {
        path: crate::model::config_dir().join(name),
        width: 8,
        height: 4,
        format: OutputFormat::Png,
        size: 128,
        preview: Arc::new(image::RgbaImage::new(8, 4)),
    }
}

fn completed_row(id: u64, output: OutputImage) -> Row {
    Row {
        id,
        name: output
            .path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        summary: "PNG · 8 × 4".into(),
        status: TaskStatus::Success(TaskResult::Processed(output)),
        seen: false,
        cancel_requested: false,
    }
}

fn open_workbench(h: &mut H) {
    h.app.settings.pet = false;
    h.app.show_workbench();
    h.hover(H::local(200.0, 60.0), 0.8);
    assert!(h.app.control_center_open);
    assert_eq!(h.app.controls.view, View::Workbench);
}

#[test]
fn workbench_follows_page_order_and_keeps_the_active_shortcut_selected() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = H::new();
    h.app.settings.visible_pages.fill(false);
    h.app.settings.visible_pages[WEATHER_PAGE] = true;
    h.app.settings.visible_pages[CONTROL_CENTER_PAGE] = true;
    h.app.settings.visible_pages[SHELF_PAGE] = true;
    h.app.settings.page_order.swap(SHELF_PAGE, CONTROL_CENTER_PAGE);
    h.app.show_page(WEATHER_PAGE);
    let navigation_point = H::local(200.0, 60.0);
    h.hover(navigation_point, 0.8);

    h.wheel(120.0);
    assert_eq!(h.app.page(), CONTROL_CENTER_PAGE);
    assert_eq!(h.app.controls.view, View::Workbench);
    h.hover(navigation_point, 0.8);
    click_control(&mut h, "control-center-shortcut");
    assert_eq!(h.app.page(), CONTROL_CENTER_PAGE);
    assert_eq!(h.app.controls.view, View::Workbench);
    click_control(&mut h, "control-center-back");
    assert_eq!(h.app.page(), WEATHER_PAGE);
    assert!(!h.app.control_center_open);

    h.hover(navigation_point, 0.8);
    h.wheel(120.0);
    h.hover(navigation_point, 0.8);
    h.wheel(120.0);
    assert_eq!(h.app.page(), SHELF_PAGE);
    assert!(!h.app.control_center_open);
}

#[test]
fn workbench_image_and_task_routes_return_without_changing_original_navigation() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = H::new();
    h.volume = Some((64, false));
    h.app.volume_ui = Some((64, false));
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
        assert_eq!(h.app.page(), CONTROL_CENTER_PAGE);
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
fn workbench_ai_assistant_and_image_editor_keep_their_return_paths() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.show_page(WEATHER_PAGE);
    let order = h.app.settings.page_order;
    open_workbench(&mut h);
    click_control(&mut h, "workbench-ai-assistant");
    assert_eq!(h.app.controls.view, View::AiAssistant);
    assert!(!h.app.ai_tools.pending());
    assert!(!h.app.ai_tools.badge().is_some());
    click_control(&mut h, "ai-image-tools");
    assert_eq!(h.app.controls.view, View::Images);
    click_control(&mut h, "control-center-back");
    assert_eq!(h.app.controls.view, View::AiAssistant);
    click_control(&mut h, "control-center-back");
    assert_eq!(h.app.controls.view, View::Workbench);
    click_control(&mut h, "control-center-back");
    assert!(!h.app.control_center_open);
    assert_eq!(h.app.page(), WEATHER_PAGE);
    assert_eq!(h.app.settings.page_order, order);
}

#[test]
fn workbench_ai_ready_badge_routes_to_assistant_on_every_dock_without_starting() {
    use crate::ai_assistant_ui::test_support;
    use crate::bar_layout::{ResidentItem, CLOCK, DEFAULT_ORDER, IMAGE_TASKS};
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    for dock in Dock::ALL {
        let mut h = H::new();
        h.app.settings.pet = false;
        h.app.settings.notifications = false;
        h.app.settings.dock = dock;
        h.app.settings.page_order.rotate_left(3);
        h.app.show_page(WEATHER_PAGE);
        h.app.collapse_for_capture();
        h.app.ai_tools = test_support::ready_state();
        let resident_order: Vec<ResidentItem> = [IMAGE_TASKS, CLOCK]
            .into_iter()
            .chain(DEFAULT_ORDER.into_iter().filter(|slot| ![IMAGE_TASKS, CLOCK].contains(slot)))
            .map(Into::into)
            .collect();
        h.app.settings.resident_order = resident_order.clone();
        let page_order = h.app.settings.page_order;
        let visible_pages = h.app.settings.visible_pages;
        for _ in 0..100 {
            super::frame_control_draw(&mut h, None, vec![]);
        }
        assert_eq!(h.app.background_task_badge().as_deref(), Some("AI 待开始"));
        test_support::assert_waiting_for_start(&h.app.ai_tools);
        assert!(!h.app.open && !h.app.control_center_open);
        let response = h
            .ctx
            .read_response(Id::new(("card", true, "image-task-badge")))
            .unwrap_or_else(|| panic!("{dock:?} must show the real AI ready badge"));
        let size = if dock.is_side() {
            egui::vec2(crate::side_dock::SIDE_W, crate::side_dock::SIDE_H)
        } else {
            egui::vec2(crate::app::WIN_W, crate::app::WIN_H)
        };
        assert!(egui::Rect::from_min_size(egui::Pos2::ZERO, size).contains_rect(response.interact_rect));
        assert!(response.interact_rect.width() > 18.0 && response.interact_rect.height() > 18.0);
        assert!(h.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text().starts_with("AI")
                && text.visual_bounding_rect().intersects(response.interact_rect)
        )), "{dock:?} must render the AI label inside its actionable badge");
        let point = response.interact_rect.center();
        super::frame_control_draw(&mut h, Some(point), vec![egui::Event::PointerMoved(point)]);
        for pressed in [true, false] {
            super::frame_control_draw(
                &mut h,
                Some(point),
                vec![egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
            );
        }
        assert!(h.app.control_center_open, "{dock:?} badge must open AI tools");
        assert_eq!(h.app.controls.view, View::AiAssistant);
        for _ in 0..75 {
            super::frame_control_draw(&mut h, Some(point), vec![]);
        }
        test_support::assert_waiting_for_start(&h.app.ai_tools);
        assert_eq!(h.app.page(), CONTROL_CENTER_PAGE);
        assert_eq!(h.app.settings.page_order, page_order);
        assert_eq!(h.app.settings.visible_pages, visible_pages);
        assert_eq!(h.app.settings.resident_order, resident_order);
    }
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
fn workbench_volume_uses_system_audio_without_leaving_the_workbench() {
    use eframe::egui::{Event, PointerButton};
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = H::new();
    h.volume = Some((40, false));
    h.app.volume_ui = Some((40, false));
    h.app.show_page(WEATHER_PAGE);
    open_workbench(&mut h);

    h.cmds.clear();
    click_control(&mut h, "control-center-mute");
    assert!(h.cmds.contains(&Cmd::ToggleMute));
    assert_eq!(h.app.volume_ui, Some((40, true)));
    assert_eq!(h.app.controls.view, View::Workbench);

    let track = h
        .ctx
        .read_response(Id::new(("card-drag", true, "control-center-volume")))
        .expect("workbench must expose the system volume slider")
        .interact_rect;
    let start = track.center();
    let end = egui::pos2(track.left() + track.width() * 0.8, track.center().y);
    h.cursor = Some(start);
    h.frame(vec![
        Event::PointerMoved(start),
        Event::PointerButton {
            pos: start,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        },
    ]);
    h.cursor = Some(end);
    h.frame(vec![Event::PointerMoved(end)]);
    h.frame(vec![Event::PointerButton {
        pos: end,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    }]);
    assert_eq!(h.app.volume_ui, Some((80, false)));
    assert!(h.cmds.contains(&Cmd::SetVolume(80)));
    assert_eq!(h.app.controls.view, View::Workbench);

    h.cmds.clear();
    h.wheel(120.0);
    assert!(h.cmds.contains(&Cmd::SetVolume(84)));
    assert_eq!(h.app.volume_ui, Some((84, false)));
    assert_eq!(h.app.controls.view, View::Workbench);
    assert_eq!(h.app.page(), CONTROL_CENTER_PAGE);
    assert!(h.app.control_center_open);
    assert!(!h
        .cmds
        .iter()
        .any(|command| matches!(command, Cmd::MusicVolume(..) | Cmd::Media(..))));

    h.volume = None;
    h.frame(vec![]);
    assert!(h.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Text(text) if text.galley.text() == "未检测到可用音频设备"
    )));
    h.cmds.clear();
    h.click(H::local(58.0, 251.0));
    h.click(end);
    h.wheel(120.0);
    assert!(!h
        .cmds
        .iter()
        .any(|command| matches!(command, Cmd::ToggleMute | Cmd::SetVolume(_))));
    assert_eq!(h.app.controls.view, View::Workbench);

    click_control(&mut h, "workbench-system-controls");
    assert_eq!(h.app.controls.view, View::Home);
    click_control(&mut h, "control-center-wifi");
    assert_eq!(h.app.controls.view, View::Wifi);
}

#[test]
fn workbench_shortcuts_respect_module_switches_and_return_source() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    for (id, target) in [
        ("workbench-developer", QUOTA_PAGE),
        ("workbench-todo", TODO_PAGE),
        ("workbench-shelf", SHELF_PAGE),
        ("workbench-calendar", CALENDAR_PAGE),
    ] {
        for enabled in [true, false] {
            let mut h = H::new();
            h.app.settings.visible_pages[target] = enabled;
            let visible_pages = h.app.settings.visible_pages;
            let page_order = h.app.settings.page_order;
            h.app.show_page(WEATHER_PAGE);
            open_workbench(&mut h);
            h.cmds.clear();
            click_control(&mut h, id);
            if enabled {
                assert_eq!(h.app.page(), target, "enabled shortcut {id}");
                assert!(!h.app.control_center_open);
                assert!(!h.app.workbench_return);
            } else {
                assert_eq!(h.app.page(), CONTROL_CENTER_PAGE, "disabled shortcut {id}");
                assert!(h.app.control_center_open);
                assert_eq!(h.app.controls.view, View::Workbench);
                assert!(h.app.settings_open, "disabled shortcut {id} opens settings");
                assert_eq!(h.app.settings_tab, crate::extras::SETTINGS_TAB_PAGES);
                assert!(!h.app.settings.visible_pages[target]);
                h.app.settings_open = false;
                h.frame(vec![]);
                assert_eq!(h.app.controls.view, View::Workbench);
                assert!(h.app.control_center_open);
                assert!(h.shapes.iter().any(|shape| matches!(&shape.shape,
                    egui::Shape::Text(text) if text.galley.text() == "去开启"
                )));
                assert!(
                    h.cmds.is_empty(),
                    "disabled shortcut {id} must not dispatch an action"
                );
            }
            assert_eq!(h.app.settings.visible_pages, visible_pages);
            assert_eq!(h.app.settings.page_order, page_order);
        }
    }
}

#[test]
fn workbench_latest_copy_keeps_the_editor_and_selected_result_and_survives_history_clear() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    let source_path = crate::model::config_dir().join("workbench-original.png");
    std::fs::create_dir_all(source_path.parent().unwrap()).unwrap();
    image::RgbaImage::new(8, 4).save(&source_path).unwrap();
    h.app.import_image_files(vec![source_path.clone()]);
    let deadline = Instant::now() + Duration::from_secs(5);
    while h.app.image_tools.source.is_none() {
        assert!(Instant::now() < deadline, "source image did not load");
        std::thread::sleep(Duration::from_millis(5));
        h.frame(vec![]);
    }
    let source = h.app.image_tools.source.clone().unwrap();
    let redactions = vec![Redaction {
        x: 1,
        y: 1,
        width: 2,
        height: 2,
    }];
    h.app.image_tools.redactions = redactions.clone();
    let older = output("workbench-older-result.png");
    let latest = output("workbench-latest-result.png");
    h.app.image_tools.rows = vec![
        completed_row(101, older.clone()),
        completed_row(102, latest.clone()),
    ];
    h.app.show_image_tasks();
    h.hover(H::local(200.0, 60.0), 0.8);
    click_control(&mut h, ("image-job-action", 101u64));
    assert!(h.app.image_tools.tab == Tab::Result);
    assert!(h.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Text(text) if text.galley.text().starts_with("#101")
    )));

    h.app.image_tools.tab = Tab::Export;
    open_workbench(&mut h);
    let copy_rect = h
        .ctx
        .read_response(Id::new(("card", true, "workbench-copy-latest")))
        .unwrap()
        .interact_rect;
    let preview_rect = h
        .ctx
        .read_response(Id::new(("card", true, "workbench-latest-result")))
        .unwrap()
        .interact_rect;
    let capture_rect = h
        .ctx
        .read_response(Id::new(("card", true, "workbench-screenshot")))
        .unwrap()
        .interact_rect;
    assert!(!copy_rect.intersects(preview_rect));
    assert!(!copy_rect.intersects(capture_rect));
    h.click(copy_rect.center());
    assert!(h.app.image_tools.copy_pending());
    assert!(
        !h.app.copy_latest_image_result(),
        "a pending copy cannot be submitted twice"
    );
    assert!(h
        .app
        .image_tools
        .copy_message(&latest.path)
        .unwrap()
        .contains("workbench-latest-result.png"));
    assert!(h.app.image_tools.copy_message(&older.path).is_none());
    assert!(h.app.image_tools.tab == Tab::Export);
    assert!(Arc::ptr_eq(
        h.app.image_tools.source.as_ref().unwrap(),
        &source
    ));
    assert_eq!(h.app.image_tools.redactions, redactions);
    assert_eq!(h.app.controls.view, View::Workbench);
    assert!(h.app.control_center_open);

    // Missing output files fail on every platform without changing the clipboard.
    let deadline = Instant::now() + Duration::from_secs(5);
    while h.app.image_tools.copy_pending() {
        assert!(Instant::now() < deadline, "copy did not finish");
        std::thread::sleep(Duration::from_millis(5));
        h.frame(vec![]);
    }
    assert!(h
        .app
        .image_tools
        .copy_message(&latest.path)
        .unwrap()
        .starts_with("复制失败"));
    assert!(h.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Text(text) if text.galley.text() == "重试复制"
    )));
    h.hover(copy_rect.center(), 1.0);
    assert!(
        h.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text().contains("workbench-latest-result.png")
        )),
        "hover feedback identifies the actual latest output"
    );

    h.app.show_image_tools();
    h.app.image_tools.tab = Tab::Result;
    h.frame(vec![]);
    assert!(
        h.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text().starts_with("#101")
        )),
        "copying latest must not replace the previously selected result"
    );
    click_control(&mut h, "image-tab-tasks");
    click_control(&mut h, "image-jobs-clear");
    assert!(h.app.image_tools.rows.is_empty());
    open_workbench(&mut h);
    let copy_rect = h
        .ctx
        .read_response(Id::new(("card", true, "workbench-copy-latest")))
        .unwrap()
        .interact_rect;
    h.click(copy_rect.center());
    assert!(h.app.image_tools.copy_pending());
    assert!(h
        .app
        .image_tools
        .copy_message(&latest.path)
        .unwrap()
        .starts_with("正在复制"));
    assert!(Arc::ptr_eq(
        h.app.image_tools.source.as_ref().unwrap(),
        &source
    ));
    assert_eq!(h.app.image_tools.redactions, redactions);
    assert_eq!(h.app.controls.view, View::Workbench);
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
            h.app.image_tools.rows = vec![completed_row(1, output("workbench-result.png"))];
            h.volume = Some((64, false));
            h.app.volume_ui = Some((64, false));
            h.app.show_workbench();
            for _ in 0..90 {
                super::frame_control_draw(&mut h, None, vec![]);
            }
            for id in [
                "workbench-images",
                "workbench-ai-assistant",
                "workbench-screenshot",
                "workbench-recording",
                "workbench-system-controls",
                "workbench-tasks",
                "workbench-developer",
                "workbench-todo",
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
            for (kind, id, min_width) in [
                ("card", "workbench-latest-result", 100.0),
                ("card", "workbench-copy-latest", 60.0),
                ("card", "control-center-mute", 20.0),
                ("card-drag", "control-center-volume", 120.0),
            ] {
                let response = h
                    .ctx
                    .read_response(Id::new((kind, true, id)))
                    .unwrap_or_else(|| panic!("{skin:?}/{dock:?}/{id} missing"));
                assert!(
                    response.interact_rect.width() > min_width
                        && response.interact_rect.height() > 18.0,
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
