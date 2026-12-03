use super::{ENV_LOCK, H};
use crate::system_controls::{
    Action, Adapter, Display, Memory, Network, Process, Security, Target, View,
};
use crate::{
    app::Cmd,
    model::{Settings, Skin},
    system_capture::Kind,
};

fn click_control(h: &mut H, id: impl std::hash::Hash) {
    let p = h
        .ctx
        .read_response(eframe::egui::Id::new(("card", true, id)))
        .unwrap()
        .rect
        .center();
    h.click(p);
}
fn devices(h: &mut H) {
    h.app.controls.displays = vec![
        Display {
            id: "screen-a".into(),
            name: "内置屏".into(),
            level: Some(50),
            note: String::new(),
        },
        Display {
            id: "screen-b".into(),
            name: "外接显示器".into(),
            level: Some(70),
            note: String::new(),
        },
    ];
    h.app.controls.wifi.adapters = vec![Adapter {
        id: "wifi-a".into(),
        name: "无线网卡".into(),
        enabled: true,
        hardware_off: false,
    }];
    h.app.controls.wifi.networks = vec![Network {
        adapter: "wifi-a".into(),
        ssid: b"Home Wi-Fi".to_vec(),
        name: "Home Wi-Fi".into(),
        signal: 85,
        profile: String::new(),
        connected: false,
        security: Security::Wpa2,
    }];
    h.app.controls.memory = Memory {
        total: 16 * 1024 * 1024 * 1024,
        available: 6 * 1024 * 1024 * 1024,
        processes: (0..8)
            .map(|i| Process {
                target: Target {
                    pid: 100 + i,
                    created: 7,
                },
                name: format!("程序 {i}.exe"),
                working_set: 300 * 1024 * 1024 - i as u64 * 30 * 1024 * 1024,
            })
            .collect(),
    };
}

#[test]
fn control_center_brightness_applies_on_release_and_selects_displays() {
    use eframe::egui::{Event, PointerButton};
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    devices(&mut h);
    h.app.show_control_center();
    h.hover(H::local(150.0, 60.0), 1.0);
    click_control(&mut h, "control-center-displays");
    h.frame(vec![]);
    assert_eq!(h.app.controls.view, View::Displays);
    click_control(&mut h, ("control-display", 1usize));
    assert_eq!(h.app.controls.display, 1);
    let start = H::local(160.0, 232.0);
    let end = H::local(43.0 + 263.0 * 0.8, 232.0);
    h.cmds.clear();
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
    assert!(!h
        .cmds
        .iter()
        .any(|c| matches!(c, Cmd::Control(Action::Brightness { .. }))));
    h.frame(vec![Event::PointerButton {
        pos: end,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    }]);
    assert!(h.cmds.contains(&Cmd::Control(Action::Brightness {
        id: "screen-b".into(),
        level: 80
    })));
    h.wheel(120.0);
    assert!(h.app.control_center_open);
    assert_eq!(h.app.controls.view, View::Displays);
    click_control(&mut h, "control-center-back");
    h.frame(vec![]);
    assert!(h.app.control_center_open);
    assert_eq!(h.app.controls.view, View::Home);
    h.app.controls.busy[0] = true;
    h.cmds.clear();
    h.click(H::local(100.0, 210.0));
    assert!(!h
        .cmds
        .iter()
        .any(|c| matches!(c, Cmd::Control(Action::Brightness { .. }))));
}

#[test]
fn control_center_wifi_routes_radio_scan_password_connection_and_disconnect() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    devices(&mut h);
    h.app.show_control_center();
    h.hover(H::local(150.0, 60.0), 1.0);
    click_control(&mut h, "control-center-wifi");
    h.frame(vec![]);
    click_control(&mut h, "control-wifi-scan");
    assert!(h
        .cmds
        .contains(&Cmd::Control(Action::WifiScan("wifi-a".into()))));
    click_control(&mut h, "control-wifi-radio");
    assert!(h.cmds.contains(&Cmd::Control(Action::WifiRadio {
        adapter: "wifi-a".into(),
        enabled: false
    })));
    click_control(&mut h, ("control-wifi-network", 0usize));
    h.frame(vec![]);
    let password = h
        .ctx
        .read_response(eframe::egui::Id::new("control-wifi-password"))
        .unwrap()
        .rect
        .center();
    h.click(password);
    h.frame(vec![eframe::egui::Event::Text("wifi-password".into())]);
    assert!(h.app.is_editing());
    assert!(h.cmds.contains(&Cmd::Focus));
    assert_eq!(h.app.controls.password, "wifi-password");
    click_control(&mut h, "control-wifi-connect");
    assert!(h.cmds.iter().any(|c|matches!(c,Cmd::Control(Action::WifiConnect{network,password}) if network.ssid==b"Home Wi-Fi"&&password=="wifi-password")));
    assert!(h.app.controls.password.is_empty());
    h.app.controls.wifi.networks[0].connected = true;
    h.frame(vec![]);
    click_control(&mut h, "control-wifi-disconnect");
    assert!(h
        .cmds
        .contains(&Cmd::Control(Action::WifiDisconnect("wifi-a".into()))));
    click_control(&mut h, "control-wifi-location");
    assert!(h
        .cmds
        .contains(&Cmd::Open("ms-settings:privacy-location".into())));
    h.app.controls.busy[1] = true;
    h.cmds.clear();
    click_control(&mut h, "control-wifi-scan");
    assert!(!h.cmds.iter().any(|c| matches!(c, Cmd::Control(_))));
}

#[test]
fn control_center_memory_trims_only_explicitly_selected_process_identities() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    devices(&mut h);
    h.app.show_page(crate::app::TODO_PAGE);
    let original = h.app.page();
    h.app.show_control_center();
    h.hover(H::local(150.0, 60.0), 1.0);
    click_control(&mut h, "control-center-memory");
    h.frame(vec![]);
    click_control(&mut h, "control-memory-processes");
    h.frame(vec![]);
    h.cmds.clear();
    click_control(&mut h, "control-memory-trim-all");
    assert!(h.cmds.contains(&Cmd::Control(Action::Trim(
        (0..8)
            .map(|i| Target {
                pid: 100 + i,
                created: 7
            })
            .collect()
    ))));
    h.cmds.clear();
    click_control(&mut h, "control-memory-trim");
    assert!(h.cmds.is_empty());
    click_control(&mut h, ("control-memory-process", 0usize));
    click_control(&mut h, ("control-memory-process", 2usize));
    click_control(&mut h, "control-memory-trim");
    assert!(h.cmds.contains(&Cmd::Control(Action::Trim(vec![
        Target {
            pid: 100,
            created: 7
        },
        Target {
            pid: 102,
            created: 7
        }
    ]))));
    click_control(&mut h, "control-list-next");
    assert!(h.app.controls.first > 0);
    h.wheel(120.0);
    assert_eq!(h.app.page(), crate::app::CONTROL_CENTER_PAGE);
    assert!(h.app.control_center_open);
    click_control(&mut h, "control-center-back");
    h.frame(vec![]);
    click_control(&mut h, "control-center-back");
    assert_eq!(h.app.page(), original);
    assert!(!h.app.control_center_open);
}

#[test]
fn control_center_capture_tools_save_independently_and_restore_windows_defaults() {
    use crate::system_capture::{Kind, Mode};
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    devices(&mut h);
    h.app.show_control_center();
    h.hover(H::local(150.0, 60.0), 1.0);
    click_control(&mut h, "control-capture-settings");
    h.frame(vec![]);
    assert_eq!(h.app.controls.view, View::CaptureTools);
    assert_eq!(h.app.settings.screenshot_tool.mode, Mode::System);
    click_control(&mut h, ("capture-mode", 2));
    h.app.controls.capture_drafts[0].shortcut = "Ctrl+Alt+A".into();
    click_control(&mut h, "capture-save");
    assert_eq!(h.app.settings.screenshot_tool.mode, Mode::Shortcut);
    click_control(&mut h, ("capture-kind", 1usize));
    click_control(&mut h, ("capture-mode", 1));
    h.frame(vec![]);
    h.cmds.clear();
    click_control(&mut h, "capture-browse");
    assert!(h.cmds.contains(&Cmd::ChooseCaptureTool(Kind::Recording)));
    let path = std::env::temp_dir().join("record tool.exe");
    h.app
        .capture_tool_file(Kind::Recording, Ok(Some(path.clone())), h.t);
    h.app.controls.capture_drafts[1].arguments = "--name \"my video\" --path=C:\\视频".into();
    click_control(&mut h, "capture-save");
    let loaded = crate::model::Settings::load();
    assert_eq!(loaded.screenshot_tool.shortcut, "Ctrl+Alt+A");
    assert_eq!(loaded.recording_tool, h.app.controls.capture_drafts[1]);
    assert_eq!(loaded.recording_tool.program, path.to_string_lossy());
    h.cursor = None;
    h.t += 60.0; // 模拟原生选择器停留一分钟；App 内的上一帧时间仍是旧值。
    h.app.capture_tool_file(Kind::Recording, Ok(None), h.t);
    h.frame(vec![]);
    assert!(
        h.app.open,
        "returning from a long file dialog leaves time to save"
    );
    assert_eq!(
        h.app.controls.capture_drafts[1].program,
        loaded.recording_tool.program
    );
    click_control(&mut h, ("capture-mode", 2));
    h.app.controls.capture_drafts[1].shortcut = "Ctrl+Ctrl+R".into();
    click_control(&mut h, "capture-save");
    assert!(matches!(h.app.controls.capture_message, Some(Err(_))));
    assert_eq!(h.app.settings.recording_tool.mode, Mode::Program);
    click_control(&mut h, ("capture-mode", 0));
    click_control(&mut h, "capture-save");
    assert_eq!(
        crate::model::Settings::load().recording_tool.mode,
        Mode::System
    );
    assert_eq!(
        crate::model::Settings::load().screenshot_tool.mode,
        Mode::Shortcut
    );
}

#[test]
fn control_center_frame_rate_does_not_keep_hidden_animations_at_high_frequency() {
    use std::time::Duration;
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    h.app.settings.frame_rate = crate::model::FrameRate::Fps120;
    h.app.show_page(crate::app::MUSIC_PAGE);
    h.frame(vec![]);
    assert!(h.repaint_after <= Duration::from_secs_f64(1. / 120.));
    h.fullscreen = true;
    h.frame(vec![]);
    assert!(h.repaint_after >= Duration::from_secs(1));
    h.fullscreen = false;
    h.screen_locked = true;
    h.frame(vec![]);
    assert!(h.repaint_after >= Duration::from_secs(1));
}

#[test]
fn control_center_frame_rate_is_saved_and_applied_to_normal_and_compatibility_views() {
    use crate::model::FrameRate;
    use std::time::Instant;
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    devices(&mut h);
    assert_eq!(
        crate::model::Settings::load().frame_rate,
        FrameRate::Fps60,
        "legacy settings default to 60"
    );
    h.app.settings.control_graphs = 5;
    h.app.settings.screenshot_tool.shortcut = "Ctrl+Alt+A".into();
    h.app.show_control_center();
    h.hover(H::local(150.0, 60.0), 1.0);
    click_control(&mut h, "control-center-frame-rate");
    h.frame(vec![]);
    assert_eq!(h.app.controls.view, View::FrameRate);
    for rate in FrameRate::ALL {
        click_control(&mut h, ("control-frame-rate", rate.fps()));
        assert_eq!(h.app.settings.frame_rate, rate);
        let saved = crate::model::Settings::load();
        assert_eq!(saved.frame_rate, rate);
        assert_eq!(saved.control_graphs, 5);
        assert_eq!(saved.screenshot_tool.shortcut, "Ctrl+Alt+A");
        let now = Instant::now();
        h.app.performance.history.clear();
        h.app
            .performance
            .history
            .push_back((now, crate::performance::Reading::default()));
        for compatibility in [false, true] {
            h.app.render_compat_running = compatibility;
            assert_eq!(h.app.frame_interval(), rate.interval(compatibility));
            assert_eq!(
                h.app.performance_frame_delay(true, now),
                Some(rate.interval(compatibility))
            );
            assert_eq!(h.app.performance_frame_delay(false, now), None);
        }
    }
    h.app.render_compat_running = false;
    click_control(&mut h, "control-center-back");
    assert_eq!(h.app.controls.view, View::Home);
}

#[test]
fn control_center_realtime_views_request_smooth_frames_and_stop_when_hidden() {
    use std::time::{Duration, Instant};
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    devices(&mut h);
    h.app.settings.pet = false;
    h.app.show_control_center();
    h.app.settings.control_graphs = 7;
    h.app.controls.show(View::Metrics);
    h.hover(H::local(160.0, 110.0), 3.0);
    let now = Instant::now();
    h.app.performance.history.push_back((
        now,
        crate::performance::Reading {
            cpu: Some(20.0),
            ..Default::default()
        },
    ));
    h.frame(vec![]);
    for rate in crate::model::FrameRate::ALL {
        for compatibility in [false, true] {
            h.app.settings.frame_rate = rate;
            h.app.render_compat_running = compatibility;
            h.frame(vec![]);
            assert_eq!(
                h.repaint_after,
                rate.interval(compatibility),
                "{rate:?}, compatibility={compatibility}"
            );
        }
    }
    h.app.settings.frame_rate = crate::model::FrameRate::Fps60;
    h.app.render_compat_running = false;
    assert!(
        h.repaint_after <= Duration::from_secs_f64(1.0 / 60.0),
        "charts cadence: {:?}",
        h.repaint_after
    );
    h.app.settings.control_graphs = 0;
    for _ in 0..90 {
        h.frame(vec![]);
    }
    assert!(
        h.repaint_after >= Duration::from_millis(100),
        "hidden charts must stop continuous repaint"
    );
    h.app.control_center_open = false;
    h.app.settings.visible_pages[crate::app::PERFORMANCE_PAGE] = true;
    h.app.show_page(crate::app::PERFORMANCE_PAGE);
    h.hover(H::local(160.0, 110.0), 3.0);
    // 控制中心停止采样后，模拟切到性能页时收到第一条新数据。
    let refreshed = Instant::now();
    h.app.performance.history.push_back((
        refreshed,
        crate::performance::Reading {
            cpu: Some(20.0),
            ..Default::default()
        },
    ));
    h.app.performance.received_at = Some(refreshed);
    h.frame(vec![]);
    assert!(
        h.repaint_after <= Duration::from_secs_f64(1.0 / 60.0),
        "original performance cadence: {:?}",
        h.repaint_after
    );
    h.app.open = false;
    h.app.settings.performance_bar = crate::performance::BarStyle::Pulse;
    h.app.performance.history.back_mut().unwrap().0 = now - Duration::from_secs(1);
    h.app.performance.received_at = Some(now - Duration::from_secs(1));
    assert!(
        h.app.performance_frame_delay(true, now).is_some(),
        "collapsed mini-chart also scrolls smoothly"
    );
    h.app.settings.performance_bar = crate::performance::BarStyle::Custom;
    assert_eq!(
        h.app.performance_frame_delay(true, now),
        None,
        "settled numeric bar returns to idle"
    );
    h.app.performance.received_at = Some(now);
    assert!(
        h.app.performance_frame_delay(true, now).is_some(),
        "new numeric values get a short smooth transition"
    );
    assert_eq!(
        h.app.performance_frame_delay(false, now),
        None,
        "locked/fullscreen-hidden views do not animate"
    );
    h.app.performance.history.back_mut().unwrap().0 = now - Duration::from_secs(4);
    assert_eq!(
        h.app.performance_frame_delay(true, now),
        None,
        "stale data stops continuous animation"
    );
}

#[test]
fn control_center_system_cleanup_requires_explicit_click_and_keeps_original_navigation() {
    use crate::system_controls::admin_memory::Selection;
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    devices(&mut h);
    h.app.show_page(crate::app::TODO_PAGE);
    let original = h.app.page();
    h.app.show_control_center();
    h.hover(H::local(150.0, 60.0), 1.0);
    click_control(&mut h, "control-center-memory");
    h.frame(vec![]);
    h.cmds.clear();
    click_control(&mut h, "control-memory-system");
    assert_eq!(h.app.controls.view, View::SystemMemory);
    assert!(h
        .cmds
        .iter()
        .all(|cmd| !matches!(cmd, Cmd::Control(Action::SystemTrim(_)))));
    h.frame(vec![]);
    for duplicate in ["control-system-cache", "control-system-both"] {
        assert!(h
            .ctx
            .read_response(eframe::egui::Id::new(("card", true, duplicate)))
            .is_none());
    }
    h.cmds.clear();
    click_control(&mut h, "control-system-standby");
    assert!(h
        .cmds
        .contains(&Cmd::Control(Action::SystemTrim(Selection::Standby))));
    h.app.controls.busy[2] = true;
    h.cmds.clear();
    click_control(&mut h, "control-system-standby");
    assert!(h.cmds.is_empty());
    click_control(&mut h, "control-center-back");
    assert_eq!(h.app.controls.view, View::Memory);
    assert_eq!(h.app.page(), crate::app::CONTROL_CENTER_PAGE);
    assert!(h.app.control_center_open);
    click_control(&mut h, "control-center-back");
    assert_eq!(h.app.controls.view, View::Home);
    click_control(&mut h, "control-center-back");
    assert_eq!(h.app.page(), original);
    assert!(!h.app.control_center_open);
}

#[test]
fn control_center_memory_optimization_respects_scope_busy_and_permission_retry() {
    use crate::system_controls::{
        Data, Event, MemoryRegion, OptimizeOptions, OptimizeResult, OptimizeStatus, OptimizeStep,
    };
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    devices(&mut h);
    h.app.show_control_center();
    h.hover(H::local(150.0, 60.0), 1.0);
    click_control(&mut h, "control-center-memory");
    h.frame(vec![]);
    h.cmds.clear();
    assert!(!h.app.controls.memory_processes);
    assert!(!h
        .cmds
        .iter()
        .any(|cmd| matches!(cmd, Cmd::Control(Action::Optimize(_)))));
    for i in 0..3usize {
        click_control(&mut h, ("control-memory-region", i));
    }
    click_control(&mut h, "control-memory-optimize");
    assert!(!h
        .cmds
        .iter()
        .any(|cmd| matches!(cmd, Cmd::Control(Action::Optimize(_)))));
    click_control(&mut h, ("control-memory-region", 1usize));
    let options = OptimizeOptions {
        working_sets: false,
        file_cache: true,
        low_priority_standby: false,
    };
    click_control(&mut h, "control-memory-optimize");
    assert!(h.cmds.contains(&Cmd::Control(Action::Optimize(options))));
    assert!(h.app.controls.begin(&Action::Optimize(options)));
    h.cmds.clear();
    click_control(&mut h, "control-memory-optimize");
    click_control(&mut h, "control-memory-refresh");
    click_control(&mut h, ("control-memory-region", 0usize));
    assert_eq!(h.app.controls.optimize_options, options);
    assert!(!h.cmds.iter().any(|cmd| matches!(cmd, Cmd::Control(_))));

    h.app.controls.apply(Event {
        lane: 2,
        result: Err("已取消管理员授权".into()),
    });
    h.frame(vec![]);
    click_control(&mut h, "control-memory-optimize");
    assert!(h.cmds.contains(&Cmd::Control(Action::Optimize(options))));
    assert!(h.app.controls.begin(&Action::Optimize(options)));
    assert!(h.app.controls.errors[2].is_none());
    let before = h.app.controls.memory.clone();
    let result = OptimizeResult {
        before_available: before.available,
        after_available: Some(before.available.saturating_sub(1024)),
        steps: vec![OptimizeStep {
            region: MemoryRegion::FileCache,
            status: OptimizeStatus::AccessDenied,
        }],
        note: "刷新失败".into(),
    };
    h.app.controls.apply(Event {
        lane: 2,
        result: Ok(Data::Optimize(None, result.clone())),
    });
    h.frame(vec![]);
    assert!(!h.app.controls.busy[2]);
    assert_eq!(h.app.controls.memory, before, "刷新失败不抹去上次快照");
    assert_eq!(h.app.controls.optimization.as_ref(), Some(&result));
    assert_eq!(result.succeeded(), 0, "优化失败不报告成功或虚构释放量");
    let response = h.ctx.read_response(eframe::egui::Id::new((
        "card",
        true,
        "control-memory-optimize-result",
    )));
    assert!(response.is_some(), "失败分项仍显示本次结果");
}

#[test]
fn control_center_memory_modes_fit_each_dock_in_both_languages() {
    use crate::{
        locale::{self, Language},
        model::Dock,
    };
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for language in [Language::Chinese, Language::English] {
        for dock in Dock::ALL {
            let mut h = H::new();
            devices(&mut h);
            h.app.settings.language = language;
            locale::set(language);
            h.app.settings.dock = dock;
            h.app.show_control_center();
            h.app.controls.show(View::Memory);
            for processes in [false, true] {
                h.app.controls.memory_processes = processes;
                for _ in 0..90 {
                    super::frame_control_draw(&mut h, None, vec![]);
                }
                let title_label = crate::tr!("内存优化", "Memory");
                let title = h
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        eframe::egui::Shape::Text(text) if text.galley.text() == title_label => {
                            Some(text.visual_bounding_rect())
                        }
                        _ => None,
                    })
                    .expect("memory title");
                for shape in &h.shapes {
                    if let eframe::egui::Shape::Text(text) = &shape.shape {
                        let bounds = text.visual_bounding_rect();
                        if text.galley.text() != title_label && shape.clip_rect.intersects(bounds) {
                            assert!(
                                !title.intersects(bounds),
                                "{language:?}/{dock:?}: title overlaps {}",
                                text.galley.text()
                            );
                        }
                    }
                }
                let primary = if processes {
                    "control-memory-trim-all"
                } else {
                    "control-memory-optimize"
                };
                for id in [
                    primary,
                    "control-memory-system-tab",
                    "control-memory-processes",
                    "control-memory-refresh",
                ] {
                    let response = h
                        .ctx
                        .read_response(eframe::egui::Id::new(("card", true, id)))
                        .unwrap();
                    assert!(
                        response.interact_rect.width() > 40.0
                            && response.interact_rect.height() > 18.0,
                        "{language:?}/{dock:?}/{id}: {:?}",
                        response.interact_rect
                    );
                }
                if !processes {
                    for i in 0..3usize {
                        let response = h
                            .ctx
                            .read_response(eframe::egui::Id::new((
                                "card",
                                true,
                                ("control-memory-region", i),
                            )))
                            .unwrap();
                        assert!(
                            response.interact_rect.height() > 25.0,
                            "{dock:?}/region {i}"
                        );
                    }
                }
            }
        }
    }
    locale::set(Language::Chinese);
}

#[test]
fn control_center_new_controls_fit_all_docks_and_render_device_previews() {
    use crate::model::Dock;
    use eframe::egui::Id;
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for dock in Dock::ALL {
        let mut h = H::new();
        devices(&mut h);
        h.app.settings.dock = dock;
        h.app.show_control_center();
        for view in [
            View::Home,
            View::Displays,
            View::Wifi,
            View::Memory,
            View::SystemMemory,
            View::CaptureTools,
            View::FrameRate,
            View::Notifications,
        ] {
            // 每页单独展开，避免累计预览超过四秒后按正常规则自动收起。
            h.app.show_control_center();
            h.app.controls.show(view);
            for _ in 0..90 {
                super::frame_control_draw(&mut h, None, vec![]);
            }
            let ids: &[&str] = match view {
                View::Home => &[
                    "control-center-wifi",
                    "control-center-memory",
                    "control-center-displays",
                    "control-center-exclude-capture",
                    "control-center-frame-rate",
                ],
                View::Workbench => &[
                    "workbench-images",
                    "workbench-system-controls",
                    "workbench-tasks",
                ],
                View::Extras => &["extras-interaction", "extras-market"],
                View::Interaction => &["island-liquid-toggle", "island-press-toggle"],
                View::Market => &[],
                View::Notifications => &["notification-dnd", "notification-clear"],
                View::Displays => &["control-displays-refresh", "control-center-brightness"],
                View::Wifi => &[
                    "control-wifi-location",
                    "control-wifi-settings",
                    "control-wifi-scan",
                ],
                View::Memory => &[
                    "control-memory-optimize",
                    "control-memory-processes",
                    "control-memory-refresh",
                    "control-memory-system",
                ],
                View::SystemMemory => &["control-system-standby", "control-system-refresh"],
                View::CaptureTools => &["capture-save"],
                View::FrameRate => &[],
                View::Metrics => &[],
                View::Images => &["image-tab-editor", "image-tab-tasks", "image-import"],
            };
            for &id in ids {
                let r = h
                    .ctx
                    .read_response(Id::new((
                        if id == "control-center-brightness" {
                            "card-drag"
                        } else {
                            "card"
                        },
                        true,
                        id,
                    )))
                    .unwrap_or_else(|| panic!("{dock:?}/{view:?}/{id} missing"));
                assert!(
                    r.interact_rect.width() > 40.0 && r.interact_rect.height() > 18.0,
                    "{dock:?}/{view:?}/{id} clipped: {:?}",
                    r.interact_rect
                );
            }
            if view == View::FrameRate {
                for rate in crate::model::FrameRate::ALL {
                    let response = h
                        .ctx
                        .read_response(Id::new(("card", true, ("control-frame-rate", rate.fps()))))
                        .unwrap();
                    assert!(
                        response.interact_rect.width() > 40.0
                            && response.interact_rect.height() > 18.0,
                        "{dock:?}/{rate:?} clipped"
                    );
                }
            }
        }
    }
    if let Some(destination) = std::env::var_os("DAOZAI_CONTROL_PREVIEW_DIR") {
        let destination = std::path::PathBuf::from(destination);
        std::fs::create_dir_all(&destination).unwrap();
        for (name, view) in [
            ("home", View::Home),
            ("displays", View::Displays),
            ("wifi", View::Wifi),
            ("memory", View::Memory),
            ("system-memory", View::SystemMemory),
            ("capture-tools", View::CaptureTools),
            ("frame-rate", View::FrameRate),
        ] {
            let mut h = H::new();
            devices(&mut h);
            h.app.show_control_center();
            h.app.controls.show(view);
            h.app.volume_ui = Some((64, false));
            if view == View::Wifi {
                h.app.controls.network = Some(h.app.controls.wifi.networks[0].clone());
            }
            if view == View::SystemMemory {
                use crate::system_controls::admin_memory::{Outcome, Report};
                h.app.controls.system_trim = Some(Report {
                    cache: Outcome::Success,
                    standby: Outcome::Success,
                    available_before: Some(6 * 1024 * 1024 * 1024),
                    available_after: Some(7 * 1024 * 1024 * 1024),
                });
            }
            if view == View::CaptureTools {
                use crate::system_capture::{Mode, Tool};
                h.app.controls.capture_drafts[0] = Tool {
                    mode: Mode::Program,
                    program: "C:\\Capture Tools\\My Capture.exe".into(),
                    arguments: "--capture region".into(),
                    ..Default::default()
                };
            }
            let mut raster = super::feature_raster();
            super::shoot_feature(
                &mut h,
                &mut raster,
                &destination,
                &format!("control-center-stage2-{name}"),
                60,
                Some(H::local(390.0, 280.0)),
                "2026-12-01",
            );
        }
    }
}

fn history(h: &mut H) {
    use std::time::{Duration, Instant};
    let now = Instant::now();
    h.app.performance.history = (0..60)
        .map(|i| {
            let reading = crate::performance::Reading {
                cpu: Some(20.0 + (i % 18) as f32 * 2.0),
                memory: Some(((4 + i / 15) as u64, 16)),
                disk_active: Some(10.0 + (i % 12) as f32 * 5.0),
                ..Default::default()
            };
            (now - Duration::from_secs(59 - i), reading)
        })
        .collect();
    h.app.performance.latest = h.app.performance.history.back().unwrap().1.clone();
}

#[test]
fn control_center_chart_selection_persists_and_can_hide_every_chart() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    history(&mut h);
    h.app.show_control_center();
    h.hover(H::local(150.0, 60.0), 1.0);
    let original = h.app.settings.performance_metrics;
    assert_eq!(h.app.settings.control_graphs, 0);
    click_control(&mut h, "control-center-metrics");
    h.frame(vec![]);
    assert_eq!(h.app.controls.view, View::Metrics);
    assert!(!h.app.control_graphs_visible());
    for bit in [1u8, 2, 4] {
        click_control(&mut h, ("control-graph-toggle", bit));
        h.frame(vec![]);
    }
    assert_eq!(h.app.settings.control_graphs, 7);
    assert_eq!(Settings::load().control_graphs, 7);
    assert_eq!(h.app.settings.performance_metrics, original);
    assert!(h.app.control_graphs_visible());
    assert!(h.app.control_requests().is_empty());
    for bit in [1u8, 2, 4] {
        assert!(h
            .ctx
            .read_response(eframe::egui::Id::new((
                "card",
                true,
                ("control-graph", bit)
            )))
            .is_some());
    }
    h.app.settings.visible_pages[crate::app::PERFORMANCE_PAGE] = false;
    assert!(h.app.control_graphs_visible(), "曲线有独立的显示开关");
    for bit in [1u8, 2, 4] {
        click_control(&mut h, ("control-graph-toggle", bit));
    }
    assert_eq!(Settings::load().control_graphs, 0);
    assert!(!h.app.control_graphs_visible());
    h.app.settings.control_graphs = 255;
    h.app.settings.save();
    assert_eq!(Settings::load().control_graphs, 7);
}

#[test]
fn control_center_charts_fit_all_skins_and_docks_and_render_preview() {
    use crate::model::Dock;
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for skin in Skin::ALL {
        for dock in Dock::ALL {
            let mut h = H::new();
            history(&mut h);
            h.app.settings.skin = skin;
            h.app.settings.dock = dock;
            h.app.settings.control_graphs = 7;
            h.app.show_control_center();
            h.app.controls.show(View::Metrics);
            for _ in 0..70 {
                super::frame_control_draw(&mut h, None, vec![]);
            }
            for bit in [1u8, 2, 4] {
                let r = h
                    .ctx
                    .read_response(eframe::egui::Id::new((
                        "card",
                        true,
                        ("control-graph", bit),
                    )))
                    .unwrap();
                assert!(
                    r.interact_rect.width() > 300.0 && r.interact_rect.height() > 60.0,
                    "{skin:?}/{dock:?}/{bit} clipped"
                );
            }
        }
    }
    if let Some(destination) = std::env::var_os("DAOZAI_CONTROL_PREVIEW_DIR") {
        let destination = std::path::PathBuf::from(destination);
        std::fs::create_dir_all(&destination).unwrap();
        let mut h = H::new();
        history(&mut h);
        h.app.show_control_center();
        h.app.controls.show(View::Metrics);
        h.app.settings.control_graphs = 7;
        let mut raster = super::feature_raster();
        super::shoot_feature(
            &mut h,
            &mut raster,
            &destination,
            "control-center-metrics",
            60,
            Some(H::local(390.0, 280.0)),
            "2026-12-01",
        );
    }
}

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
    assert_eq!(h.app.page(), crate::app::CONTROL_CENTER_PAGE);
    assert_eq!(h.app.settings.page_order, order);
    assert_eq!(h.app.settings.visible_pages, enabled);
    h.click(H::local(21.0, 18.0));
    assert!(!h.app.control_center_open);
    assert_eq!(h.app.page(), crate::app::WEATHER_PAGE);

    // 唯一启用的原页面仍可进入控制中心，也可通过导航回到原页面。
    h.app.settings.visible_pages.fill(false);
    h.app.settings.visible_pages[crate::app::WEATHER_PAGE] = true;
    h.app.settings.visible_pages[crate::app::CONTROL_CENTER_PAGE] = true;
    h.hover(H::local(150.0, 60.0), 0.7);
    let shortcut = h
        .ctx
        .read_response(eframe::egui::Id::new((
            "card",
            true,
            "control-center-shortcut",
        )))
        .unwrap()
        .rect
        .center();
    h.click(shortcut);
    assert!(h.app.control_center_open);
    assert_eq!(h.app.page(), crate::app::CONTROL_CENTER_PAGE);
    assert_eq!(h.app.controls.view, View::Workbench);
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
            assert!(
                h.cmds.contains(&Cmd::SystemCapture(kind)),
                "{skin:?}: {kind:?}, open={} center={} hit={:?} cmds={:?} button={:?}",
                h.app.open,
                h.app.control_center_open,
                h.hit,
                h.cmds,
                h.ctx.read_response(eframe::egui::Id::new((
                    "card",
                    true,
                    "control-center-screenshot"
                )))
            );
            assert!(
                !h.app.settings.exclude_from_capture,
                "启动按钮不悄悄改用户的截图排除设置"
            );
        }
        let privacy = h
            .ctx
            .read_response(eframe::egui::Id::new((
                "card",
                true,
                "control-center-exclude-capture",
            )))
            .unwrap()
            .rect
            .center();
        h.click(privacy);
        assert_eq!(h.app.capture_exclusion_request, Some(true));
        assert!(
            !Settings::load().exclude_from_capture,
            "窗口确认排除成功后才保存设置"
        );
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
    h.frame(vec![
        Event::PointerMoved(start),
        Event::PointerButton {
            pos: start,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        },
    ]);
    let end = H::local(87.0 + 239.0 * 0.8, 79.0);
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
    assert!(!h
        .cmds
        .iter()
        .any(|cmd| matches!(cmd, Cmd::MusicVolume(..) | Cmd::Media(..))));
}

#[test]
fn control_center_opens_without_hover_and_capture_failure_is_visible() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.show_control_center();
    for _ in 0..120 {
        h.frame(vec![]);
    }
    assert!(h.app.open);
    assert!(h.app.current_width() > crate::app::PW - 1.0);
    h.app.collapse_for_capture();
    for _ in 0..30 {
        h.frame(vec![]);
    }
    assert!(!h.app.open);
    h.app.capture_failed("截图工具未能启动");
    for _ in 0..60 {
        h.frame(vec![]);
    }
    assert!(h.app.open && h.app.control_center_open);
    assert!(h.shapes.iter().any(|s| matches!(&s.shape, eframe::egui::Shape::Text(t) if t.galley.text() == "截图工具未能启动")));
}

#[test]
fn control_center_scroll_does_not_change_the_covered_task_list() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.show_page(crate::app::TODO_PAGE);
    h.app.todos.items = (0..8)
        .map(|i| crate::model::TodoItem::new(format!("任务 {i}")))
        .collect();
    h.app.todo_first = 2;
    h.app.show_control_center();
    h.hover(H::local(230.0, 120.0), 1.0);
    h.wheel(120.0);
    assert_eq!(h.app.todo_first, 2);
    assert!(
        !h.app.control_center_open,
        "音量以外的滚轮应继续用于页面导航"
    );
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
    h.frame(vec![Event::PointerButton {
        pos: start,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    }]);
    h.hover(Pos2::new(700.0, 350.0), 0.4);
    assert!(h.app.open && h.app.control_center_open);
    h.frame(vec![Event::PointerButton {
        pos: Pos2::new(700.0, 350.0),
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    }]);
    h.volume = None;
    h.hover(H::local(200.0, 79.0), 0.2);
    h.cmds.clear();
    h.click(H::local(58.0, 79.0));
    assert!(!h
        .cmds
        .iter()
        .any(|cmd| matches!(cmd, Cmd::ToggleMute | Cmd::SetVolume(_))));
}

#[test]
fn control_center_capture_controls_fit_every_dock() {
    use crate::model::Dock;
    use eframe::egui::{Event, Id, PointerButton};
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for dock in Dock::ALL {
        let mut h = H::new();
        h.app.settings.dock = dock;
        h.app.show_control_center();
        for _ in 0..100 {
            super::frame_control_draw(&mut h, None, vec![]);
        }
        for id in [
            "control-center-screenshot",
            "control-center-recording",
            "control-center-back",
            "control-center-shortcut",
        ] {
            let response = h
                .ctx
                .read_response(Id::new(("card", true, id)))
                .unwrap_or_else(|| panic!("{dock:?}: missing {id}"));
            assert!(
                response.interact_rect.width() > 18.0 && response.interact_rect.height() > 14.0,
                "{dock:?}: {id} clipped"
            );
        }
        let back = h
            .ctx
            .read_response(Id::new(("card", true, "control-center-back")))
            .unwrap()
            .interact_rect
            .center();
        for pressed in [true, false] {
            super::frame_control_draw(
                &mut h,
                Some(back),
                vec![
                    Event::PointerMoved(back),
                    Event::PointerButton {
                        pos: back,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        assert!(
            !h.app.control_center_open,
            "{dock:?}: back button must work"
        );
    }
}

#[cfg(feature = "sdk-js")]
#[test]
fn control_center_suspends_the_covered_plugins_keyboard_session() {
    use eframe::egui::{Event, Key, Modifiers};
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    let id = "example.keyboard-pages";
    h.app
        .plugins
        .install(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("spike/examples/keyboard-pages/plugin.json"),
        )
        .unwrap();
    h.app.plugins.enable(id, true).unwrap();
    h.app.show_status_page(id);
    h.hover(H::local(325.0, 18.0), 0.8);
    h.click(H::local(325.0, 18.0));
    assert!(h.cmds.contains(&Cmd::Focus));
    let plugin_page = h.app.page();
    h.app.show_control_center();
    assert!(!h.app.is_plugin_status_page());
    h.frame(vec![Event::Key {
        key: Key::Num2,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    for _ in 0..12 {
        h.frame(vec![]);
    }
    assert!(h.app.control_center_open);
    assert_eq!(h.app.page(), crate::app::CONTROL_CENTER_PAGE);
    assert_ne!(h.app.page(), plugin_page);
    assert!(
        h.app.plugins.status_pages().any(|(plugin, _)| plugin == id),
        "覆盖面板不能卸载或停用原插件"
    );
}

#[test]
fn control_center_without_audio_keeps_capture_available_and_renders_preview() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.show_control_center();
    h.hover(H::local(150.0, 60.0), 1.0);
    assert!(h.shapes.iter().any(|s| matches!(&s.shape, eframe::egui::Shape::Text(t) if t.galley.text() == "未检测到可用音频设备")));
    h.click(H::local(58.0, 79.0));
    assert!(!h
        .cmds
        .iter()
        .any(|cmd| matches!(cmd, Cmd::ToggleMute | Cmd::SetVolume(_))));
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
            super::shoot_feature(
                &mut h,
                &mut raster,
                &destination,
                &format!("control-center-{}", skin.key()),
                60,
                Some(H::local(150.0, 60.0)),
                "2026-12-01",
            );
        }
    }
}
