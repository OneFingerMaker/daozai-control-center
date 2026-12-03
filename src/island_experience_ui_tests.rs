use super::{ENV_LOCK, H};
use crate::{
    app::{Cmd, Env, CANVAS_W, MUSIC_PAGE, WEATHER_PAGE, WIN_H, WIN_W},
    island_interaction::OpenMode,
    model::Dock,
    system_controls::View,
};
use eframe::egui::{self, Color32, Id, Pos2, Rect, Vec2};

fn quiet_harness() -> H {
    let mut h = H::new();
    h.app.settings.pet = false;
    h.app.settings.notifications = false;
    if h.app.market.automatic() {
        h.app.market.toggle_automatic();
    }
    h
}

/// Like H::frame, with all four canvas sizes, a screen for the real header
/// grip, and the actual native hit/region retained for assertions.
fn frame(h: &mut H, cursor: Option<Pos2>, events: Vec<egui::Event>) {
    h.t += 1.0 / 60.0;
    h.cursor = cursor;
    let size = if h.app.settings.dock.is_side() {
        Vec2::new(crate::side_dock::SIDE_W, crate::side_dock::SIDE_H)
    } else {
        Vec2::new(WIN_W, WIN_H)
    };
    let env = Env {
        t: h.t,
        clock: "09:41:00".into(),
        today: "2026-12-03".into(),
        date: "12月3日 周四".into(),
        cursor,
        screen: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0))),
        media: h.media.clone(),
        volume: h.volume,
        bt_ready: true,
        ..Default::default()
    };
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(CANVAS_W.max(size.x), size.y),
        )),
        time: Some(h.t),
        events,
        focused: true,
        ..Default::default()
    };
    let output = h.ctx.run(raw, |ctx| {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let out = h.app.frame(ui, Rect::from_min_size(Pos2::ZERO, size), &env);
                h.hit = out.hit;
                h.region = out.region;
                h.animating = out.animating;
                h.repaint_after = out.repaint_after;
                h.cmds.extend(out.cmds);
            });
    });
    h.shapes = output.shapes;
}

fn settle(h: &mut H, cursor: Option<Pos2>, frames: usize) {
    for _ in 0..frames {
        frame(h, cursor, vec![]);
    }
}
fn click(h: &mut H, point: Pos2) {
    frame(h, Some(point), vec![egui::Event::PointerMoved(point)]);
    for pressed in [true, false] {
        frame(
            h,
            Some(point),
            vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            }],
        );
    }
}
fn control(h: &mut H, id: impl std::hash::Hash) {
    let response = h
        .ctx
        .read_response(Id::new(("card", true, id)))
        .expect("expected live island control");
    assert!(response.interact_rect.is_positive());
    click(h, response.interact_rect.center());
    let cursor = h.cursor;
    settle(h, cursor, 3);
}
fn handle(h: &H) -> egui::Response {
    let response = h
        .ctx
        .read_response(Id::new("island-open-handle"))
        .expect("click-only or paused island must expose an explicit handle");
    assert!(response.interact_rect.width() >= 20.0);
    assert!(response.interact_rect.height() >= 10.0);
    assert!(
        h.hit.contains_rect(response.interact_rect),
        "visible handle must be included in native input: {:?} {:?}",
        response.interact_rect,
        h.hit
    );
    assert!(h.region.contains_rect(response.interact_rect));
    response
}

#[test]
fn extras_routes_return_to_workbench_without_renumbering_existing_pages() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = quiet_harness();
    h.app.settings.page_order.rotate_left(2);
    h.app.show_page(WEATHER_PAGE);
    let order = h.app.settings.page_order;
    let visible = h.app.settings.visible_pages;
    h.app.show_workbench();
    settle(&mut h, Some(H::local(200.0, 60.0)), 80);
    assert!(!h.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Text(text) if text.galley.text().contains("AI 操作助手"))));
    control(&mut h, "island-extras-entry");
    assert_eq!(h.app.controls.view, View::Extras);
    let cursor = h.cursor;
    settle(&mut h, cursor, 60);
    super::image_task_ui_tests::optional_preview(&h, "island-more-tools", None);
    for (entry, view, preview) in [
        (
            "extras-interaction",
            View::Interaction,
            "island-interaction",
        ),
        ("extras-market", View::Market, "market-empty"),
    ] {
        control(&mut h, entry);
        assert_eq!(h.app.controls.view, view);
        let cursor = h.cursor;
        settle(&mut h, cursor, 8);
        assert!(
            !h.app.market.busy(),
            "market previews cannot make live HTTP requests"
        );
        super::image_task_ui_tests::optional_preview(&h, preview, None);
        control(&mut h, "control-center-back");
        assert_eq!(h.app.controls.view, View::Extras);
    }
    control(&mut h, "control-center-back");
    assert_eq!(h.app.controls.view, View::Workbench);
    control(&mut h, "control-center-back");
    assert!(!h.app.control_center_open);
    assert_eq!(h.app.page(), WEATHER_PAGE);
    assert_eq!(h.app.settings.page_order, order);
    assert_eq!(h.app.settings.visible_pages, visible);
}

#[test]
fn english_extras_navigation_translates_visible_controls_and_keeps_labels_inside_buttons() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = quiet_harness();
    h.app.settings.language = crate::locale::Language::English;
    crate::locale::set(crate::locale::Language::English);

    let labels = |h: &H, expected: &[&str]| {
        for label in expected {
            let shape = h.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == *label => Some((shape, text)),
                _ => None,
            }).unwrap_or_else(|| panic!("missing English label: {label}"));
            assert!(shape.0.clip_rect.expand(1.0).contains_rect(shape.1.visual_bounding_rect()),
                "English label is clipped: {label}");
        }
    };
    let button_label = |h: &H, id: Id, label: &str| {
        let response = h.ctx.read_response(id).expect("expected translated control");
        let bounds = h.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == label => Some(text.visual_bounding_rect()),
            _ => None,
        }).unwrap_or_else(|| panic!("missing English button label: {label}"));
        assert!(response.rect.expand(1.0).contains_rect(bounds),
            "English label escapes its button: {label}: {bounds:?}, {:?}", response.rect);
    };

    h.app.show_workbench();
    settle(&mut h, Some(H::local(200.0, 60.0)), 80);
    labels(&h, &["Workbench", "More tools"]);
    button_label(&h, Id::new(("card", true, "island-extras-entry")), "More tools");
    control(&mut h, "island-extras-entry");
    settle(&mut h, Some(H::local(200.0, 60.0)), 60);
    labels(&h, &["More tools", "Island interaction", "Clipboard history", "Market watch"]);
    super::image_task_ui_tests::optional_preview(&h, "island-more-tools-english", None);

    control(&mut h, "extras-interaction");
    settle(&mut h, Some(H::local(200.0, 60.0)), 60);
    labels(&h, &["Interaction", "Open mode", "• Hover to open", "Click to open",
        "Keep open", "Liquid drag", "Press feedback", "On", "Theme"]);
    let text_bounds = |label: &str| {
        h.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == label => Some(text.visual_bounding_rect()),
            _ => None,
        }).unwrap_or_else(|| panic!("missing header label: {label}"))
    };
    let title = text_bounds("Interaction");
    for header_label in ["12月3日 周四", "09:41"] {
        let bounds = text_bounds(header_label);
        assert!(!title.intersects(bounds),
            "interaction title overlaps header {header_label}: {title:?}, {bounds:?}");
    }
    for (index, label) in ["• Hover to open", "Click to open", "Keep open"].into_iter().enumerate() {
        button_label(&h, Id::new(("card", true, ("island-mode", index))), label);
    }
    super::image_task_ui_tests::optional_preview(&h, "island-interaction-english", None);

    control(&mut h, "control-center-back");
    assert_eq!(h.app.controls.view, View::Extras);
    control(&mut h, "extras-market");
    settle(&mut h, Some(H::local(200.0, 60.0)), 60);
    labels(&h, &["Market watch", "Add symbol", "Auto refresh · Off", "Refresh quotes",
        "Remove symbol", "Read only · No trading"]);
    for (id, label) in [("market-add", "Add symbol"), ("market-auto", "Auto refresh · Off"),
        ("market-refresh", "Refresh quotes"), ("market-remove", "Remove symbol")] {
        button_label(&h, Id::new(("card", true, id)), label);
    }
    assert!(!h.app.market.busy(), "English navigation cannot start a market request");
    super::image_task_ui_tests::optional_preview(&h, "market-empty-english", None);
    control(&mut h, "control-center-back");
    control(&mut h, "control-center-back");
    assert_eq!(h.app.controls.view, View::Workbench);

    h.app.interaction.config.mode = OpenMode::Click;
    for dock in Dock::ALL {
        h.app.settings.dock = dock;
        h.app.interaction.pause();
        h.app.collapse_for_capture();
        settle(&mut h, None, 100);
        labels(&h, &["Show"]);
        button_label(&h, handle(&h).id, "Show");
        h.app.interaction.paused = false;
        settle(&mut h, None, 3);
        labels(&h, &["Open"]);
        button_label(&h, handle(&h).id, "Open");
    }
    crate::locale::set(crate::locale::Language::Chinese);
}

#[test]
fn click_mode_pass_by_stays_closed_and_real_handle_opens_on_every_dock() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for dock in Dock::ALL {
        let mut h = quiet_harness();
        h.app.settings.dock = dock;
        h.app.interaction.config.mode = OpenMode::Click;
        h.app.collapse_for_capture();
        settle(&mut h, None, 90);
        let body = match dock {
            Dock::Top => Pos2::new(WIN_W / 2.0, 15.0),
            Dock::Bottom => Pos2::new(WIN_W / 2.0, WIN_H - 15.0),
            Dock::Left => Pos2::new(15.0, crate::side_dock::SIDE_H / 2.0),
            Dock::Right => Pos2::new(
                crate::side_dock::SIDE_W - 15.0,
                crate::side_dock::SIDE_H / 2.0,
            ),
        };
        settle(&mut h, Some(body), 75);
        assert!(
            !h.app.open,
            "{dock:?} passing over the body must not open click mode"
        );
        let response = handle(&h);
        click(&mut h, response.interact_rect.center());
        settle(&mut h, None, 80);
        assert!(h.app.open, "{dock:?} explicit handle must open the island");
        assert_eq!(h.app.interaction.config.mode, OpenMode::Click);
    }
}

#[test]
fn click_and_always_modes_escape_pause_and_restore_on_every_dock() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for dock in Dock::ALL {
        for mode in [OpenMode::Click, OpenMode::Always] {
            let mut h = quiet_harness();
            h.app.settings.dock = dock;
            h.app.interaction.config.mode = mode;
            h.app.show_page(WEATHER_PAGE);
            settle(&mut h, None, 80);
            let cursor = h.hit.center();
            frame(
                &mut h,
                Some(cursor),
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: Some(egui::Key::Escape),
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }],
            );
            settle(&mut h, None, 100);
            assert!(
                h.app.interaction.paused && !h.app.open,
                "{dock:?} {mode:?} Esc must pause"
            );
            let response = handle(&h);
            click(&mut h, response.interact_rect.center());
            settle(&mut h, None, 80);
            assert!(h.app.open && !h.app.interaction.paused);
            assert_eq!(h.app.interaction.config.mode, mode);
        }
    }
}

#[test]
fn liquid_drag_visible_body_keeps_native_hit_and_painted_region() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // The native Windows preference may disable liquid feedback while leaving
    // positioning available. Check the rendered body in either preference.
    let animations = crate::bar_layout::animations_enabled();
    let bounds = crate::display_layout::Bounds {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    for dock in Dock::ALL {
        let mut h = quiet_harness();
        h.app.settings.dock = dock;
        let start = super::island_drag_header(&mut h, bounds, 1.0);
        super::island_drag_frame(&mut h, bounds, 1.0, Some(start), Some(true));
        for _ in 0..20 {
            super::island_drag_frame(&mut h, bounds, 1.0, Some(start), None);
        }
        assert!(h.app.dragging_position(), "{dock:?}: animations={animations}");
        assert!(h.app.interaction.config.liquid_drag,
            "{dock:?}: liquid drag must remain enabled; animations={animations}");
        if dock == Dock::Top && animations {
            let near = start + crate::island_interaction::inward(dock) * 50.0;
            for _ in 0..40 {
                super::island_drag_frame(&mut h, bounds, 1.0, Some(near), None);
            }
            super::image_task_ui_tests::optional_preview_region(
                &h,
                "island-liquid-bridge",
                None,
                h.region,
            );
            let far = start + crate::island_interaction::inward(dock) * 100.0;
            for _ in 0..15 {
                super::island_drag_frame(&mut h, bounds, 1.0, Some(far), None);
            }
            super::image_task_ui_tests::optional_preview_region(
                &h,
                "island-liquid-drop",
                None,
                h.region,
            );
        }
        let pulled = start + crate::island_interaction::inward(dock) * 100.0;
        for _ in 0..40 {
            super::island_drag_frame(&mut h, bounds, 1.0, Some(pulled), None);
        }
        assert_eq!(h.app.settings.dock, dock);
        if animations {
            assert!(
                h.app.interaction.gap() > 20.0,
                "{dock:?}: animations={animations}, liquid_drag={}, gap={}",
                h.app.interaction.config.liquid_drag,
                h.app.interaction.gap(),
            );
        } else {
            assert_eq!(h.app.interaction.gap(), 0.0, "{dock:?}: animations={animations}");
            assert!(
                !h.shapes.iter().any(|shape| match &shape.shape {
                    // The bridge is an opaque mesh; the static classic body
                    // includes transparent vertices around its feathered edge.
                    egui::Shape::Mesh(mesh) => !mesh.vertices.is_empty()
                        && mesh.vertices.iter().all(|vertex| vertex.color == Color32::BLACK),
                    egui::Shape::Circle(circle) => circle.fill == Color32::BLACK,
                    _ => false,
                }),
                "{dock:?}: disabled animations must not paint a liquid bridge or drop",
            );
        }
        let body = h
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect)
                    if rect.fill == Color32::BLACK
                        && rect.rect.width() > 24.0
                        && rect.rect.height() > 12.0 =>
                {
                    Some(rect.rect)
                }
                egui::Shape::Path(path) if !animations && path.fill == Color32::BLACK => {
                    Some(Rect::from_points(&path.points))
                }
                egui::Shape::Mesh(mesh) if !animations => {
                    let mut bounds = Rect::NOTHING;
                    for vertex in &mesh.vertices {
                        if vertex.color == Color32::BLACK {
                            bounds.extend_with(vertex.pos);
                        }
                    }
                    (bounds.width() > 24.0 && bounds.height() > 12.0).then_some(bounds)
                }
                _ => None,
            })
            .max_by(|a, b| a.area().total_cmp(&b.area()))
            .unwrap_or_else(|| panic!("{dock:?}: the actual classic body must be painted; animations={animations}"));
        assert!(
            h.hit.contains(body.center()),
            "{dock:?}: body {body:?} escaped native input {:?}; animations={animations}",
            h.hit
        );
        assert!(
            h.region.contains_rect(body),
            "{dock:?}: native region clipped body {body:?}; animations={animations}"
        );
        if matches!(dock, Dock::Top | Dock::Bottom) {
            let edge = if dock == Dock::Top { body.center_top() } else { body.center_bottom() };
            let point = edge + crate::island_interaction::inward(dock) * 3.0;
            assert!(h.hit.contains(point), "{dock:?}: the body edge must keep native input: {body:?}, {:?}; animations={animations}", h.hit);
        }
        if dock == Dock::Top && animations {
            super::image_task_ui_tests::optional_preview(&h, "island-liquid-drag", None);
        }
        super::island_drag_frame(&mut h, bounds, 1.0, Some(pulled), Some(false));
        for _ in 0..100 {
            super::island_drag_frame(&mut h, bounds, 1.0, None, None);
        }
        assert_eq!(h.app.interaction.gap(), 0.0);
        assert!(!h.app.dragging_position());
    }
}

#[test]
fn header_double_click_pauses_without_stealing_music_buttons() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = quiet_harness();
    h.media = crate::smtc::NowPlaying {
        source: "cloudmusic.exe".into(),
        title: "界面测试歌曲".into(),
        artist: "示例".into(),
        playing: true,
        duration: 120.0,
        ..Default::default()
    };
    h.app.show_page(MUSIC_PAGE);
    settle(&mut h, Some(H::local(210.0, 80.0)), 80);
    h.cmds.clear();
    control(&mut h, "m-play");
    control(&mut h, "m-play");
    assert_eq!(
        h.cmds
            .iter()
            .filter(|cmd| matches!(cmd, Cmd::Media(crate::smtc::Transport::Toggle)))
            .count(),
        2
    );
    assert!(
        !h.app.interaction.paused,
        "music controls keep their own double click behaviour"
    );
    h.cmds.clear();
    let grip = h
        .ctx
        .read_response(Id::new(("card-drag", true, "island-position")))
        .expect("expanded header must expose its existing drag grip");
    click(&mut h, grip.interact_rect.center());
    click(&mut h, grip.interact_rect.center());
    settle(&mut h, Some(grip.interact_rect.center()), 90);
    assert!(
        h.app.interaction.paused && !h.app.open,
        "pause must survive the next want/morph frames"
    );
    assert!(!h.app.dragging_position());
    assert!(!h.cmds.iter().any(|cmd| matches!(cmd, Cmd::Media(_))));
    let response = handle(&h);
    click(&mut h, response.interact_rect.center());
    settle(&mut h, None, 75);
    assert!(h.app.open && !h.app.interaction.paused);
    assert_eq!(h.app.page(), MUSIC_PAGE);
}
