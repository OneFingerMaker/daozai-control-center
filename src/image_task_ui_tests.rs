use super::{ENV_LOCK, H};
use crate::{
    app::{Cmd, CONTROL_CENTER_PAGE, SHELF_PAGE, WEATHER_PAGE},
    image_task_ui::{pixel_redaction, Tab},
    image_tasks::{OutputFormat, OutputImage, Redaction, TaskResult, TaskStatus},
    model::{Dock, Settings},
    system_controls::View,
};
use eframe::egui::{self, Event, Id, PointerButton, Pos2, Rect, Vec2};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

fn fixture() -> (PathBuf, image::RgbaImage, Vec<u8>) {
    let path = crate::model::config_dir().join("图片流程原件.png");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let pixels = image::RgbaImage::from_fn(96, 48, |x, y| {
        image::Rgba([40 + x as u8, 60 + y as u8, (x + y) as u8, 255])
    });
    pixels.save(&path).unwrap();
    let encoded = std::fs::read(&path).unwrap();
    (path, pixels, encoded)
}

fn click_control(h: &mut H, id: impl std::hash::Hash) {
    let response = h
        .ctx
        .read_response(Id::new(("card", true, id)))
        .expect("the image control must be visible");
    assert!(response.interact_rect.width() > 15.0 && response.interact_rect.height() > 15.0);
    h.click(response.interact_rect.center());
}

fn wait_for(h: &mut H, description: &str, ready: impl Fn(&H) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready(h) {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {description}: {:?}",
            h.app.image_tools.message
        );
        std::thread::sleep(Duration::from_millis(5));
        h.frame(vec![]);
    }
}

fn drop_into_editor(h: &mut H, path: PathBuf) {
    h.app.show_image_tools();
    h.hover(H::local(200.0, 60.0), 1.0);
    h.dropped_files.push(egui::DroppedFile {
        path: Some(path.clone()),
        ..Default::default()
    });
    h.frame(vec![]);
    wait_for(h, "real image decoding", |h| {
        h.app.image_tools.source.is_some()
    });
    assert_eq!(h.app.image_tools.source.as_ref().unwrap().source_path, path);
    h.frame(vec![]);
}

fn canvas(h: &H) -> Rect {
    h.ctx
        .read_response(Id::new(("card-drag", true, "image-redaction-canvas")))
        .expect("the decoded image must have a redaction canvas")
        .rect
}

fn drag(h: &mut H, start: Pos2, end: Pos2) {
    h.hover(start, 0.05);
    h.frame(vec![Event::PointerButton {
        pos: start,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    }]);
    h.cursor = Some(end);
    h.frame(vec![Event::PointerMoved(end)]);
    h.frame(vec![Event::PointerButton {
        pos: end,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    }]);
}

fn finished_output(h: &mut H) -> OutputImage {
    wait_for(h, "real image encoding", |h| {
        h.app.image_tools.rows[0].status.is_terminal()
    });
    match &h.app.image_tools.rows[0].status {
        TaskStatus::Success(TaskResult::Processed(output)) => output.clone(),
        status => panic!("image processing failed: {status:?}"),
    }
}

fn named_texture(h: &H, name: &str) -> egui::TextureId {
    h.ctx
        .tex_manager()
        .read()
        .allocated()
        .find_map(|(id, metadata)| (metadata.name == name).then_some(*id))
        .unwrap_or_else(|| panic!("missing actual image texture: {name}"))
}

pub(super) fn optional_preview(h: &H, name: &str, output: Option<&OutputImage>) {
    optional_preview_region(h,name,output,h.hit);
}

pub(super) fn optional_preview_region(h: &H, name: &str, output: Option<&OutputImage>, capture:Rect) {
    let Some(directory) = std::env::var_os("DAOZAI_IMAGE_PREVIEW_DIR") else {
        return;
    };
    let directory = PathBuf::from(directory);
    std::fs::create_dir_all(&directory).unwrap();
    let ppp = h.ctx.pixels_per_point();
    let width = (crate::app::CANVAS_W * ppp) as u32;
    let height = (crate::app::WIN_H * ppp) as u32;
    let mut raster = crate::preview_raster::Raster::new(width as usize, height as usize);
    let mut textures = egui::TexturesDelta::default();
    textures.set.push((
        egui::TextureId::default(),
        egui::epaint::ImageDelta::full(
            h.ctx.fonts(|fonts| fonts.image()),
            egui::TextureOptions::LINEAR,
        ),
    ));
    if let Some(source) = h
        .app
        .image_tools
        .source
        .as_ref()
        .map(|source| &source.preview)
    {
        textures.set.push((
            named_texture(h, "image-source-preview"),
            egui::epaint::ImageDelta::full(
                egui::ColorImage::from_rgba_unmultiplied(
                    [source.width() as usize, source.height() as usize],
                    source.as_raw(),
                ),
                egui::TextureOptions::LINEAR,
            ),
        ));
    }
    if let Some(mask) = h
        .ctx
        .tex_manager()
        .read()
        .allocated()
        .find_map(|(id, metadata)| (metadata.name == "image-redaction-ink").then_some(*id))
    {
        textures.set.push((
            mask,
            egui::epaint::ImageDelta::full(
                egui::ColorImage::new([1, 1], egui::Color32::BLACK),
                egui::TextureOptions::NEAREST,
            ),
        ));
    }
    if let Some(output) = output {
        let pixels = &output.preview;
        textures.set.push((
            named_texture(h, "image-output-preview"),
            egui::epaint::ImageDelta::full(
                egui::ColorImage::from_rgba_unmultiplied(
                    [pixels.width() as usize, pixels.height() as usize],
                    pixels.as_raw(),
                ),
                egui::TextureOptions::LINEAR,
            ),
        ));
    }
    raster.update_textures(&textures);
    raster.buf.fill([0.20, 0.24, 0.32, 1.0]);
    raster.draw(&h.ctx.tessellate(h.shapes.clone(), ppp), ppp);
    let mut rgba = Vec::new();
    raster.to_rgba8(&mut rgba);
    let image = image::RgbaImage::from_raw(width, height, rgba).unwrap();
    let bounds = capture.expand(8.0).intersect(Rect::from_min_size(
        Pos2::ZERO,
        Vec2::new(crate::app::CANVAS_W, crate::app::WIN_H),
    ));
    image::imageops::crop_imm(
        &image,
        (bounds.left() * ppp).floor() as u32,
        (bounds.top() * ppp).floor() as u32,
        (bounds.width() * ppp).floor() as u32,
        (bounds.height() * ppp).floor() as u32,
    )
    .to_image()
    .save(directory.join(format!("{name}.png")))
    .unwrap();
}

#[test]
fn image_tools_control_center_entry_returns_without_renumbering_pages() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    h.app.settings.page_order.rotate_left(4);
    h.app.show_page(WEATHER_PAGE);
    let order = h.app.settings.page_order;
    let visible = h.app.settings.visible_pages;
    h.app.show_control_center();
    h.hover(H::local(200.0, 60.0), 1.0);
    click_control(&mut h, "control-image-tools");
    h.hover(H::local(200.0, 60.0), 0.7);
    assert_eq!(h.app.controls.view, View::Images);
    assert_eq!(h.app.page(), CONTROL_CENTER_PAGE);
    assert!(matches!(h.app.image_tools.tab, Tab::Editor));
    click_control(&mut h, "image-import");
    assert!(h.cmds.contains(&Cmd::ChooseImage));
    click_control(&mut h, "control-center-back");
    h.frame(vec![]);
    assert_eq!(h.app.controls.view, View::Home);
    click_control(&mut h, "control-center-back");
    assert!(!h.app.control_center_open);
    assert_eq!(h.app.page(), WEATHER_PAGE);
    assert_eq!(h.app.settings.page_order, order);
    assert_eq!(h.app.settings.visible_pages, visible);
    h.app.settings.save();
    assert_eq!(Settings::load().page_order, order);
    assert_eq!(Settings::load().visible_pages, visible);
}

#[test]
fn image_tools_explicit_drop_loads_with_shelf_disabled() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    h.app.settings.visible_pages[SHELF_PAGE] = false;
    h.app.show_page(WEATHER_PAGE);
    let (path, pixels, _) = fixture();
    drop_into_editor(&mut h, path);
    let source = h.app.image_tools.source.as_ref().unwrap();
    assert_eq!((source.width, source.height), pixels.dimensions());
    assert_eq!(source.preview.as_ref(), &pixels);
    assert!(h.app.shelf.items.is_empty());
    assert!(h.app.image_drop_active());
    assert!(
        h.file_drop_zone.is_some(),
        "the explicit editor remains a native drop target without the shelf"
    );
    assert_eq!(h.app.page(), CONTROL_CENTER_PAGE);
    assert!(!h.app.settings.visible_pages[SHELF_PAGE]);
}

#[test]
fn image_tools_ordinary_png_drop_keeps_the_existing_shelf_route() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.show_page(WEATHER_PAGE);
    let (path, _, original) = fixture();
    h.dropped_files.push(egui::DroppedFile {
        path: Some(path.clone()),
        ..Default::default()
    });
    h.frame(vec![]);
    assert_eq!(h.app.page(), SHELF_PAGE);
    assert!(!h.app.control_center_open);
    assert!(h.app.image_tools.source.is_none());
    assert_eq!(h.app.shelf.items, vec![path.clone()]);
    assert_eq!(crate::model::Shelf::load().items, vec![path.clone()]);
    assert_eq!(std::fs::read(path).unwrap(), original);
}

#[test]
fn image_tools_redacts_real_pixels_encodes_webp_and_runs_result_actions() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    let (path, original_pixels, original_bytes) = fixture();
    drop_into_editor(&mut h, path.clone());
    let preview = canvas(&h);
    // Fit the image on both axes. Use subpixel bounds so outward
    // rounding is unambiguous even when the island animation settles.
    let scale = (preview.width() / 96.0).min(preview.height() / 48.0);
    let origin = preview.center() - Vec2::new(96.0, 48.0) * scale / 2.0;
    drag(
        &mut h,
        origin + Vec2::new(16.25, 8.25) * scale,
        origin + Vec2::new(40.25, 24.25) * scale,
    );
    let mask = Redaction {
        x: 16,
        y: 8,
        width: 25,
        height: 17,
    };
    assert_eq!(h.app.image_tools.redactions, vec![mask]);
    h.frame(vec![]);
    optional_preview(&h, "image-editor-redacted", None);
    click_control(&mut h, "image-tab-export");
    click_control(&mut h, ("image-format", 2usize));
    assert_eq!(h.app.image_tools.format, OutputFormat::WebP);
    click_control(&mut h, "image-process");
    assert!(matches!(h.app.image_tools.tab, Tab::Tasks));
    assert!(
        matches!(h.app.image_tools.rows[0].status, TaskStatus::Queued),
        "submission first publishes a queued task"
    );
    let output = finished_output(&mut h);
    assert_eq!(output.format, OutputFormat::WebP);
    assert_eq!(
        image::guess_format(&std::fs::read(&output.path).unwrap()).unwrap(),
        image::ImageFormat::WebP
    );
    let decoded = image::open(&output.path).unwrap().to_rgba8();
    assert_eq!(decoded.dimensions(), original_pixels.dimensions());
    for (x, y, pixel) in decoded.enumerate_pixels() {
        let redacted =
            x >= mask.x && x < mask.x + mask.width && y >= mask.y && y < mask.y + mask.height;
        assert_eq!(
            *pixel,
            if redacted {
                image::Rgba([0, 0, 0, 255])
            } else {
                *original_pixels.get_pixel(x, y)
            },
            "unexpected output pixel at ({x}, {y})"
        );
    }
    assert_eq!(output.preview.as_ref(), &decoded);
    assert_eq!(std::fs::read(&path).unwrap(), original_bytes);
    assert_ne!(output.path, path);
    h.frame(vec![]);
    assert!(h.shapes.iter().any(
        |s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().starts_with("完成 ·"))
    ));
    let id = h.app.image_tools.rows[0].id;
    click_control(&mut h, ("image-job-action", id));
    h.frame(vec![]);
    assert!(matches!(h.app.image_tools.tab, Tab::Result));
    assert!(h.app.image_tools.rows[0].seen);
    optional_preview(&h, "image-result-webp", Some(&output));
    h.cmds.clear();
    click_control(&mut h, "image-result-open");
    click_control(&mut h, "image-result-reveal");
    assert!(h.cmds.contains(&Cmd::Open(output.path.clone())));
    assert!(h.cmds.contains(&Cmd::Reveal(output.path.clone())));
    click_control(&mut h, "image-result-copy");
    assert!(
        h.app.image_tools.pending(),
        "the copy button starts background work"
    );
    let copying = h.app.image_tools.copy_message(&output.path).unwrap();
    let output_name = output.path.file_name().unwrap().to_str().unwrap();
    assert!(copying.starts_with("正在复制"));
    assert!(
        copying.contains(output_name),
        "copy progress must identify the actual output"
    );
    wait_for(&mut h, "clipboard worker completion", |h| {
        !h.app.image_tools.pending()
    });
    let copied = h.app.image_tools.copy_message(&output.path).unwrap();
    assert!(
        copied.contains(output_name),
        "copy outcomes must retain the actual output identity"
    );
    assert!(
        !copied.starts_with("正在复制"),
        "native clipboard errors must also reach the UI"
    );
    #[cfg(not(windows))]
    assert!(copied.contains("复制图片目前仅支持 Windows"));
    let copied = copied.to_owned();
    click_control(&mut h, "image-tab-result");
    click_control(&mut h, "image-tab-tasks");
    click_control(&mut h, "image-tab-result");
    assert_eq!(
        h.app.image_tools.copy_message(&output.path),
        Some(copied.as_str())
    );
    assert_eq!(std::fs::read(path).unwrap(), original_bytes);
    assert_eq!(image::open(output.path).unwrap().to_rgba8(), decoded);
}

#[test]
fn image_tools_cancelled_task_can_be_retried_from_its_real_button() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    let path = crate::model::config_dir().join("取消与重试.png");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // Incompressible pixels keep the first real PNG encoder busy while the
    // second request is cancelled through its UI button. The queue stays at two.
    image::RgbaImage::from_fn(768, 384, |x, y| {
        let mut value = (x + y * 768).wrapping_add(0x9e37_79b9);
        value = (value ^ (value >> 16)).wrapping_mul(0x85eb_ca6b);
        value = (value ^ (value >> 13)).wrapping_mul(0xc2b2_ae35);
        value ^= value >> 16;
        image::Rgba([value as u8, (value >> 8) as u8, (value >> 16) as u8, 255])
    })
    .save(&path)
    .unwrap();
    drop_into_editor(&mut h, path.clone());
    click_control(&mut h, "image-process");
    h.frame(vec![]);
    click_control(&mut h, "image-tab-editor");
    h.frame(vec![]);
    click_control(&mut h, "image-process");
    h.frame(vec![]);
    assert_eq!(h.app.image_tools.rows.len(), 2);
    let cancelled_id = h.app.image_tools.rows[1].id;
    assert!(
        !h.app.image_tools.rows[1].status.is_terminal(),
        "the second real request must still be cancellable"
    );
    click_control(&mut h, ("image-job-action", cancelled_id));
    wait_for(&mut h, "cooperative task cancellation", |h| {
        h.app.image_tools.rows[1].status.is_terminal()
    });
    assert!(matches!(
        h.app.image_tools.rows[1].status,
        TaskStatus::Cancelled
    ));
    assert!(
        h.app.image_tools.rows[1].cancel_requested,
        "the cancelled snapshot retains its cancellation flag"
    );
    h.frame(vec![]);
    assert!(h.shapes.iter().any(
        |shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "重试")
    ));
    let submitted_summary = h.app.image_tools.rows[1].summary.clone();
    h.app.image_tools.format = OutputFormat::WebP;
    h.app.image_tools.quality = 17;
    h.app.image_tools.redactions = vec![Redaction {
        x: 0,
        y: 0,
        width: 8,
        height: 8,
    }];
    click_control(&mut h, ("image-job-detail", cancelled_id));
    h.frame(vec![]);
    assert!(h.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Text(text) if text.galley.text().contains(&submitted_summary)
            && text.galley.text().contains("已取消"))));
    optional_preview(&h, "image-cancelled-task-detail", None);
    click_control(&mut h, ("image-detail-action", cancelled_id));
    assert_eq!(
        h.app.image_tools.rows.len(),
        3,
        "a terminal cancellation flag must not disable Retry; message={:?}; row={:?}",
        h.app.image_tools.message,
        h.app.image_tools.rows[1].status
    );
    let retried_id = h.app.image_tools.rows[2].id;
    assert_ne!(retried_id, cancelled_id);
    assert!(matches!(
        h.app.image_tools.rows[2].status,
        TaskStatus::Queued
    ));
    wait_for(&mut h, "real retried PNG encoding", |h| {
        h.app.image_tools.rows[2].status.is_terminal()
    });
    let TaskStatus::Success(TaskResult::Processed(output)) = &h.app.image_tools.rows[2].status
    else {
        panic!(
            "retry did not complete successfully: {:?}",
            h.app.image_tools.rows[2].status
        );
    };
    assert_eq!(
        image::open(&output.path).unwrap().to_rgba8().dimensions(),
        (768, 384)
    );
    assert_eq!(
        output.format,
        OutputFormat::Png,
        "retry must use the original format"
    );
    assert_eq!(
        image::open(&output.path).unwrap().to_rgba8(),
        image::open(path).unwrap().to_rgba8(),
        "retry must use the original redactions rather than the edited draft"
    );
    assert_eq!(h.app.image_tools.rows[2].summary, submitted_summary);
    assert!(matches!(
        h.app.image_tools.rows[1].status,
        TaskStatus::Cancelled
    ));
    h.frame(vec![]);
    click_control(&mut h, ("image-detail-action", retried_id));
    h.frame(vec![]);
    assert!(h.app.image_tools.tab == Tab::Result);
}

#[test]
fn image_tools_redaction_image_textures_keep_full_opacity_across_light_and_glass_skins() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    let (path, _, _) = fixture();
    drop_into_editor(&mut h, path);
    let preview = canvas(&h);
    drag(
        &mut h,
        preview.center() - Vec2::splat(20.0),
        preview.center() + Vec2::splat(20.0),
    );
    assert_eq!(h.app.image_tools.redactions.len(), 1);
    let source = named_texture(&h, "image-source-preview");
    let ink = named_texture(&h, "image-redaction-ink");
    assert_ne!(source, ink);
    for skin in [
        crate::model::Skin::Classic,
        crate::model::Skin::GlassLight,
        crate::model::Skin::GlassDark,
    ] {
        h.app.settings.skin = skin;
        h.hover(H::local(200.0, 60.0), 0.7);
        for (name, id) in [
            ("image-source-preview", source),
            ("image-redaction-ink", ink),
        ] {
            assert_eq!(
                named_texture(&h, name),
                id,
                "skin changes must retain the actual image textures"
            );
            let mesh = h
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Mesh(mesh) if mesh.texture_id == id => Some(mesh),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{skin:?} must draw {name} as an image mesh"));
            assert!(
                mesh.vertices
                    .iter()
                    .all(|vertex| vertex.color == egui::Color32::WHITE),
                "{skin:?}/{name} must bypass skin recolouring and transparency"
            );
            assert!(mesh.calc_bounds().is_positive());
        }
    }
}

#[test]
fn image_tools_zoom_reverse_and_outside_drags_map_to_original_pixels() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    let (path, _, _) = fixture();
    drop_into_editor(&mut h, path);
    let preview = canvas(&h);
    h.hover(preview.center(), 0.05);
    h.wheel(2.0_f32.ln() / 0.004);
    assert!(
        h.app.image_drop_active(),
        "zooming the editor must not navigate away"
    );
    let scale = (preview.width() / 96.0).min(preview.height() / 48.0) * 2.0;
    let origin = preview.center() - Vec2::new(96.0, 48.0) * scale / 2.0;
    drag(
        &mut h,
        origin + Vec2::new(72.25, 32.25) * scale,
        origin + Vec2::new(24.25, 16.25) * scale,
    );
    assert_eq!(
        h.app.image_tools.redactions,
        vec![Redaction {
            x: 24,
            y: 16,
            width: 49,
            height: 17
        }]
    );
    click_control(&mut h, "image-undo");
    assert!(h.app.image_tools.redactions.is_empty());
    click_control(&mut h, "image-fit");
    let preview = canvas(&h);
    let scale = (preview.width() / 96.0).min(preview.height() / 48.0);
    let origin = preview.center() - Vec2::new(96.0, 48.0) * scale / 2.0;
    drag(
        &mut h,
        origin + Vec2::new(60.25, 32.25) * scale,
        preview.min - Vec2::splat(20.0),
    );
    assert_eq!(
        h.app.image_tools.redactions,
        vec![Redaction {
            x: 0,
            y: 0,
            width: 61,
            height: 33
        }]
    );
    let image = Rect::from_min_size(Pos2::new(-30.0, 20.0), Vec2::new(480.0, 240.0));
    assert_eq!(
        pixel_redaction(
            Rect::from_two_pos(image.max + Vec2::splat(50.0), image.min - Vec2::splat(50.0)),
            image,
            96,
            48
        ),
        Some(Redaction {
            x: 0,
            y: 0,
            width: 96,
            height: 48
        })
    );
    assert!(pixel_redaction(
        Rect::from_min_size(image.max + Vec2::splat(1.0), Vec2::splat(20.0)),
        image,
        96,
        48
    )
    .is_none());
}

#[test]
fn image_tools_background_jobs_finish_after_navigation_and_badges_work_on_every_edge() {
    use crate::bar_layout::{ResidentItem, CLOCK, DEFAULT_ORDER, IMAGE_TASKS};
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for dock in Dock::ALL {
        let mut h = H::new();
        h.app.settings.pet = false;
        h.app.settings.notifications = false;
        let (path, _, _) = fixture();
        drop_into_editor(&mut h, path);
        click_control(&mut h, "image-process");
        assert!(matches!(
            h.app.image_tools.rows[0].status,
            TaskStatus::Queued
        ));
        h.app.show_page(WEATHER_PAGE);
        h.app.collapse_for_capture();
        h.cursor = None;
        let output = finished_output(&mut h);
        assert!(output.path.is_file());
        assert!(!h.app.control_center_open);
        assert!(!h.app.open, "processing must not reopen a collapsed island");
        assert_eq!(h.app.page(), WEATHER_PAGE);
        assert!(!h.app.image_tools.rows[0].seen);
        h.app.settings.dock = dock;
        let order: Vec<ResidentItem> = [IMAGE_TASKS, CLOCK]
            .into_iter()
            .chain(
                DEFAULT_ORDER
                    .into_iter()
                    .filter(|slot| ![IMAGE_TASKS, CLOCK].contains(slot)),
            )
            .map(Into::into)
            .collect();
        h.app.settings.resident_order = order.clone();
        for _ in 0..100 {
            super::frame_control_draw(&mut h, None, vec![]);
        }
        let response = h
            .ctx
            .read_response(Id::new(("card", true, "image-task-badge")))
            .unwrap_or_else(|| panic!("{dock:?} must show the real completed task badge"));
        let size = if dock.is_side() {
            Vec2::new(crate::side_dock::SIDE_W, crate::side_dock::SIDE_H)
        } else {
            Vec2::new(crate::app::WIN_W, crate::app::WIN_H)
        };
        assert!(
            Rect::from_min_size(Pos2::ZERO, size).contains_rect(response.interact_rect),
            "{dock:?} badge must remain on screen"
        );
        assert!(response.interact_rect.width() > 18.0 && response.interact_rect.height() > 18.0);
        let point = response.interact_rect.center();
        super::frame_control_draw(&mut h, Some(point), vec![Event::PointerMoved(point)]);
        for pressed in [true, false] {
            super::frame_control_draw(
                &mut h,
                Some(point),
                vec![Event::PointerButton {
                    pos: point,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
            );
        }
        assert!(
            h.app.control_center_open,
            "{dock:?} badge must open the task panel"
        );
        assert_eq!(h.app.controls.view, View::Images);
        assert!(matches!(h.app.image_tools.tab, Tab::Tasks));
        assert_eq!(h.app.page(), CONTROL_CENTER_PAGE);
        assert_eq!(h.app.settings.resident_order, order);
        // Opening a panel no longer marks clipped or hidden rows as read.
        // Let the real card expand until this row is fully visible.
        for _ in 0..75 {
            super::frame_control_draw(&mut h, Some(point), vec![]);
        }
        assert!(h.app.image_tools.rows[0].seen);
    }
}

#[test]
fn image_tools_presets_produce_real_formats_and_exact_downscaled_dimensions() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    let path = crate::model::config_dir().join("宽图预设原件.png");
    let pixels = image::RgbaImage::from_fn(3000, 60, |x, y| {
        image::Rgba([(x % 255) as u8, y as u8, 80, 255])
    });
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    pixels.save(&path).unwrap();
    let original = std::fs::read(&path).unwrap();
    drop_into_editor(&mut h, path.clone());
    assert!((canvas(&h).height() - 160.0).abs() < 0.1);
    for (preset, format, dimensions) in [
        (0usize, OutputFormat::Png, (3000, 60)),
        (1usize, OutputFormat::Jpeg, (1920, 38)),
        (2usize, OutputFormat::WebP, (1280, 25)),
    ] {
        click_control(&mut h, "image-tab-editor");
        click_control(&mut h, ("image-preset", preset));
        assert_eq!(h.app.image_tools.format, format);
        assert_eq!(h.app.image_tools.quality, 80);
        click_control(&mut h, "image-tab-export");
        h.frame(vec![]);
        let expected = format!("{} × {}", dimensions.0, dimensions.1);
        assert!(h.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text().contains(&expected))
        }), "export must predict the encoder dimensions");
        click_control(&mut h, "image-process");
        let index = h.app.image_tools.rows.len() - 1;
        wait_for(&mut h, "preset output", |h| {
            h.app.image_tools.rows[index].status.is_terminal()
        });
        let TaskStatus::Success(TaskResult::Processed(output)) =
            &h.app.image_tools.rows[index].status
        else {
            panic!("preset output failed");
        };
        assert_eq!(output.format, format);
        assert_eq!((output.width, output.height), dimensions);
        assert_eq!(
            image::open(&output.path).unwrap().to_rgba8().dimensions(),
            dimensions
        );
        assert!(h.app.image_tools.rows[index].summary.contains(&expected));
    }
    assert_eq!(std::fs::read(path).unwrap(), original);
    click_control(&mut h, "image-tab-export");
    click_control(&mut h, ("image-max-edge", 3usize));
    h.frame(vec![]);
    assert!(h.shapes.iter().any(|shape| {
        matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text().contains("自定义"))
    }));
    assert!(
        h.app.image_tools.rows[2].summary.contains("1280 × 25"),
        "submitted parameters stay frozen"
    );
}

#[test]
fn image_tools_filters_use_task_identity_and_keep_latest_result_after_history_clear() {
    use crate::image_task_ui::Row;
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    let (path, _, _) = fixture();
    drop_into_editor(&mut h, path);
    click_control(&mut h, "image-process");
    let output = finished_output(&mut h);
    h.app.image_tools.tab = Tab::Editor;
    h.app.image_tools.rows = (0..7)
        .map(|index| Row {
            id: 100 + index,
            name: format!("任务 {index}"),
            summary: "PNG · 96 × 48".into(),
            status: if index == 6 {
                TaskStatus::Cancelled
            } else if index == 5 {
                TaskStatus::Failed("synthetic failure".into())
            } else {
                TaskStatus::Success(TaskResult::Processed(output.clone()))
            },
            seen: false,
            cancel_requested: false,
        })
        .collect();
    h.frame(vec![]);
    click_control(&mut h, "image-tab-tasks");
    h.frame(vec![]);
    assert!(h.app.image_tools.rows[..4].iter().all(|row| row.seen));
    assert!(
        h.app.image_tools.rows[4..].iter().all(|row| !row.seen),
        "off-page tasks stay unread"
    );
    click_control(&mut h, ("image-jobs-filter", 3usize));
    h.frame(vec![]);
    assert!(
        !h.app.image_tools.rows[4].seen,
        "filtered-out tasks stay unread"
    );
    assert!(h.app.image_tools.rows[5..].iter().all(|row| row.seen));
    click_control(&mut h, ("image-jobs-filter", 2usize));
    click_control(&mut h, "image-jobs-next");
    h.frame(vec![]);
    assert!(h.app.image_tools.rows[4].seen);
    click_control(&mut h, ("image-job-action", 104u64));
    h.frame(vec![]);
    assert!(h.app.image_tools.tab == Tab::Result);
    assert!(h.shapes.iter().any(|shape| {
        matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text().starts_with("#104"))
    }), "filtered actions must keep the original task id");
    click_control(&mut h, "image-tab-tasks");
    click_control(&mut h, "image-jobs-clear");
    assert!(h.app.image_tools.rows.is_empty());
    assert!(output.path.exists());
    h.app.show_workbench();
    h.hover(H::local(200.0, 60.0), 0.5);
    click_control(&mut h, "workbench-latest-result");
    h.frame(vec![]);
    assert!(h.app.image_tools.tab == Tab::Result);
    h.cmds.clear();
    let drag_rect = h
        .ctx
        .read_response(Id::new(("card-drag", true, "image-result-drag")))
        .unwrap()
        .rect;
    drag(
        &mut h,
        drag_rect.center(),
        drag_rect.center() + Vec2::new(12.0, 0.0),
    );
    assert!(
        h.cmds.contains(&Cmd::DragFile(output.path)),
        "drag delivers the actual output file"
    );
}

#[test]
fn image_tools_keyboard_actions_stay_scoped_to_the_editor_without_dialogs() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    let (path, _, _) = fixture();
    drop_into_editor(&mut h, path);
    let mask = Redaction {
        x: 1,
        y: 1,
        width: 4,
        height: 4,
    };
    h.app.image_tools.redactions = vec![mask, mask];
    let key = |key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers {
            ctrl: true,
            ..Default::default()
        },
    };
    assert!(
        h.cmds.contains(&Cmd::Focus),
        "explicit import requests a local keyboard session"
    );
    h.app.show_image_tools();
    h.hover(H::local(200.0, 60.0), 0.2);
    h.cmds.clear();
    h.frame(vec![key(egui::Key::Z), key(egui::Key::Enter)]);
    assert_eq!(
        h.app.image_tools.redactions,
        vec![mask, mask],
        "hovering alone must not start a keyboard session"
    );
    assert!(h.app.image_tools.rows.is_empty());
    assert!(!h.cmds.contains(&Cmd::Focus));
    h.click(canvas(&h).center());
    assert!(
        h.cmds.contains(&Cmd::Focus),
        "an explicit workspace click requests native focus"
    );
    assert!(h.app.is_editing());
    h.frame(vec![key(egui::Key::Z)]);
    assert_eq!(h.app.image_tools.redactions, vec![mask]);
    h.app.settings_open = true;
    h.frame(vec![key(egui::Key::Enter)]);
    assert!(h.app.image_tools.rows.is_empty());
    h.app.settings_open = false;
    h.app.show_page(WEATHER_PAGE);
    h.frame(vec![key(egui::Key::Z), key(egui::Key::Enter)]);
    assert_eq!(h.app.image_tools.redactions, vec![mask]);
    assert!(h.app.image_tools.rows.is_empty());
    h.app.show_image_tools();
    h.hover(H::local(200.0, 60.0), 0.5);
    h.click(canvas(&h).center());
    h.frame(vec![key(egui::Key::Enter)]);
    assert_eq!(h.app.image_tools.rows.len(), 1);
    assert!(h.app.image_tools.tab == Tab::Tasks);
    finished_output(&mut h);
}

fn ctrl_key(key: egui::Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers {
            ctrl: true,
            ..Default::default()
        },
    }
}

#[test]
fn image_tools_clear_can_be_undone_as_a_group_between_later_draws() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    let (path, _, _) = fixture();
    drop_into_editor(&mut h, path);
    let preview = canvas(&h);
    drag(
        &mut h,
        preview.min + Vec2::new(40.0, 30.0),
        preview.min + Vec2::new(80.0, 60.0),
    );
    let first = h.app.image_tools.redactions.clone();
    drag(
        &mut h,
        preview.min + Vec2::new(110.0, 70.0),
        preview.min + Vec2::new(150.0, 110.0),
    );
    let both = h.app.image_tools.redactions.clone();
    assert_eq!(both.len(), 2);
    click_control(&mut h, "image-clear");
    assert!(h.app.image_tools.redactions.is_empty());
    // Clicking disabled Clear must not add another empty undo step.
    click_control(&mut h, "image-clear");
    drag(
        &mut h,
        preview.min + Vec2::new(190.0, 40.0),
        preview.min + Vec2::new(220.0, 70.0),
    );
    assert_eq!(h.app.image_tools.redactions.len(), 1);
    click_control(&mut h, "image-undo");
    assert!(h.app.image_tools.redactions.is_empty());
    h.frame(vec![ctrl_key(egui::Key::Z)]);
    assert_eq!(h.app.image_tools.redactions, both);
    h.frame(vec![ctrl_key(egui::Key::Z)]);
    assert_eq!(h.app.image_tools.redactions, first);
    click_control(&mut h, "image-undo");
    assert!(h.app.image_tools.redactions.is_empty());
    click_control(&mut h, "image-undo");
    assert!(h.app.image_tools.redactions.is_empty());
}

#[test]
fn image_tools_close_confirmation_can_cancel_without_losing_the_draft_or_undo() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    let (path, _, _) = fixture();
    drop_into_editor(&mut h, path.clone());
    let preview = canvas(&h);
    drag(
        &mut h,
        preview.min + Vec2::new(40.0, 30.0),
        preview.min + Vec2::new(80.0, 60.0),
    );
    let draft = h.app.image_tools.redactions.clone();
    click_control(&mut h, "image-close");
    h.frame(vec![]);
    assert_eq!(h.app.image_tools.source.as_ref().unwrap().source_path, path);
    h.frame(vec![ctrl_key(egui::Key::Z), ctrl_key(egui::Key::Enter)]);
    drag(
        &mut h,
        preview.min + Vec2::new(15.0, 15.0),
        preview.min + Vec2::new(30.0, 30.0),
    );
    assert_eq!(h.app.image_tools.redactions, draft);
    assert!(
        h.app.image_tools.rows.is_empty(),
        "confirmation blocks processing shortcuts"
    );
    click_control(&mut h, "image-discard-cancel");
    h.frame(vec![]);
    assert_eq!(h.app.image_tools.redactions, draft);
    click_control(&mut h, "image-close");
    h.frame(vec![]);
    h.frame(vec![Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    }]);
    h.frame(vec![]);
    assert!(
        h.app.open,
        "Esc cancels the discard confirmation without collapsing the editor"
    );
    assert_eq!(h.app.image_tools.source.as_ref().unwrap().source_path, path);
    assert_eq!(h.app.image_tools.redactions, draft);
    click_control(&mut h, "image-undo");
    assert!(
        h.app.image_tools.redactions.is_empty(),
        "cancel keeps the original undo history"
    );
    click_control(&mut h, "image-close");
    assert!(
        h.app.image_tools.source.is_none(),
        "a clean image closes directly"
    );
    assert!(path.is_file());
}

#[test]
fn image_tools_replacing_a_redacted_image_requires_confirmation_and_preserves_queued_pixels() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    let (path, _, _) = fixture();
    let replacement = path.with_file_name("待替换图片.png");
    image::RgbaImage::from_pixel(18, 12, image::Rgba([200, 100, 50, 255]))
        .save(&replacement)
        .unwrap();
    drop_into_editor(&mut h, path.clone());
    let preview = canvas(&h);
    drag(
        &mut h,
        preview.min + Vec2::new(40.0, 30.0),
        preview.min + Vec2::new(80.0, 60.0),
    );
    let draft = h.app.image_tools.redactions.clone();
    click_control(&mut h, "image-process");
    h.app.import_image_files(vec![replacement.clone()]);
    h.frame(vec![]);
    assert_eq!(h.app.image_tools.source.as_ref().unwrap().source_path, path);
    click_control(&mut h, "image-discard-cancel");
    h.frame(vec![]);
    assert_eq!(h.app.image_tools.redactions, draft);
    h.app.import_image_files(vec![replacement.clone()]);
    h.frame(vec![]);
    click_control(&mut h, "image-discard-confirm");
    wait_for(&mut h, "confirmed replacement image", |h| {
        h.app
            .image_tools
            .source
            .as_ref()
            .is_some_and(|source| source.source_path == replacement)
    });
    assert!(h.app.image_tools.redactions.is_empty());
    click_control(&mut h, "image-undo");
    assert!(
        h.app.image_tools.redactions.is_empty(),
        "new images cannot undo into old redactions"
    );
    let output = finished_output(&mut h);
    let pixels = image::open(output.path).unwrap().to_rgba8();
    assert_eq!(pixels.dimensions(), (96, 48));
    assert_eq!(
        *pixels.get_pixel(draft[0].x, draft[0].y),
        image::Rgba([0, 0, 0, 255])
    );
    assert!(path.is_file());
}

#[test]
fn image_tools_real_decode_errors_survive_every_tab_and_empty_states_have_actions() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    let bad = crate::model::config_dir().join("损坏图片.png");
    std::fs::create_dir_all(bad.parent().unwrap()).unwrap();
    std::fs::write(&bad, b"not a PNG image").unwrap();
    h.app.import_image_files(vec![bad]);
    h.hover(H::local(200.0, 60.0), 0.8);
    wait_for(&mut h, "real damaged image error", |h| {
        h.app.image_tools.message.is_some()
    });
    assert!(h.app.image_tools.source.is_none());
    let error = h.app.image_tools.message.clone().unwrap();
    for tab in [
        "image-tab-export",
        "image-tab-tasks",
        "image-tab-result",
        "image-tab-result",
        "image-tab-editor",
    ] {
        click_control(&mut h, tab);
        h.frame(vec![]);
        assert_eq!(h.app.image_tools.message.as_deref(), Some(error.as_str()));
    }
    click_control(&mut h, "image-tab-tasks");
    click_control(&mut h, "image-jobs-import");
    assert!(h.cmds.contains(&Cmd::ChooseImage));
    click_control(&mut h, "image-jobs-editor");
    assert!(h.app.image_tools.tab == Tab::Editor);
    click_control(&mut h, "image-tab-result");
    h.cmds.clear();
    click_control(&mut h, "image-result-import");
    assert!(h.cmds.contains(&Cmd::ChooseImage));
    click_control(&mut h, "image-result-editor");
    assert!(h.app.image_tools.tab == Tab::Editor);
}

#[test]
fn image_tools_first_import_guidance_stays_outside_the_preview() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    let (path, _, _) = fixture();
    drop_into_editor(&mut h, path);
    let guidance = h
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == "拖动框选打码，也可直接处理" => {
                Some(text.visual_bounding_rect())
            }
            _ => None,
        })
        .expect("first imported image must explain the next action");
    let preview = canvas(&h);
    assert!(
        !guidance.intersects(preview),
        "guidance must not cover image pixels"
    );
    let process = h
        .ctx
        .read_response(Id::new(("card", true, "image-process")))
        .unwrap()
        .rect;
    assert!(
        !guidance.intersects(process),
        "guidance must not displace or overlap Process"
    );
    drag(
        &mut h,
        preview.center() - Vec2::splat(12.0),
        preview.center() + Vec2::splat(12.0),
    );
    h.frame(vec![]);
    assert!(!h.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Text(text) if text.galley.text() == "拖动框选打码，也可直接处理")));
}

#[test]
fn image_tools_full_error_details_scroll_and_return_to_the_same_filtered_page() {
    use crate::image_task_ui::Row;
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    let pixels = std::sync::Arc::new(image::RgbaImage::from_pixel(
        2,
        2,
        image::Rgba([1, 2, 3, 255]),
    ));
    let long_error = format!(
        "{}最后一行：请检查输出目录权限",
        "无法写入包含很长文件名的目标目录，请检查路径和写入权限。\n".repeat(35)
    );
    h.app.image_tools.rows = (0..9u64)
        .map(|index| Row {
            id: 100 + index,
            name: format!("任务-{index}.png"),
            summary: "PNG · 96 × 48 · 打码 3 处".into(),
            status: if index < 2 {
                TaskStatus::Success(TaskResult::Processed(OutputImage {
                    path: PathBuf::from("unused.png"),
                    width: 2,
                    height: 2,
                    format: OutputFormat::Png,
                    size: 16,
                    preview: pixels.clone(),
                }))
            } else {
                TaskStatus::Failed(long_error.clone())
            },
            seen: false,
            cancel_requested: false,
        })
        .collect();
    h.app.show_image_tasks();
    h.hover(H::local(200.0, 60.0), 0.8);
    click_control(&mut h, ("image-jobs-filter", 3usize));
    click_control(&mut h, "image-jobs-next");
    h.frame(vec![]);
    assert!(h.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Text(text) if text.galley.text() == "5–7 / 7")));
    click_control(&mut h, ("image-job-detail", 107u64));
    h.frame(vec![]);
    let details = |h: &H| {
        h.shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text)
                    if text.galley.text().contains("最后一行：请检查输出目录权限") =>
                {
                    assert!(text.galley.text().contains("#107 任务-7.png"));
                    assert!(text.galley.text().contains("PNG · 96 × 48 · 打码 3 处"));
                    assert!(
                        text.galley.rows.len() > 35,
                        "full error must wrap instead of using an ellipsis"
                    );
                    Some((shape.clip_rect, text.visual_bounding_rect()))
                }
                _ => None,
            })
            .expect("the complete error must be laid out in the reading area")
    };
    let (clip, before) = details(&h);
    assert!(before.bottom() > clip.bottom());
    let reader = h
        .ctx
        .read_response(Id::new(("card-drag", true, "image-detail-scroll")))
        .unwrap()
        .rect;
    optional_preview(&h, "image-task-details", None);
    h.click(reader.center());
    let key = |key, pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Default::default(),
    };
    h.frame(vec![key(egui::Key::End, true)]);
    h.frame(vec![key(egui::Key::End, false)]);
    let (_, at_end) = details(&h);
    assert!(
        at_end.bottom() <= clip.bottom() + 1.0,
        "End must reach the complete error"
    );
    h.frame(vec![key(egui::Key::PageUp, true)]);
    h.frame(vec![key(egui::Key::PageUp, false)]);
    let (_, page_up) = details(&h);
    assert!(
        page_up.top() > at_end.top() + 50.0,
        "PageUp must scroll after clicking the reader"
    );
    for _ in 0..2 {
        h.frame(vec![key(egui::Key::ArrowUp, true)]);
        h.frame(vec![key(egui::Key::ArrowUp, false)]);
        assert!(
            h.ctx
                .read_response(Id::new(("card-drag", true, "image-detail-scroll")))
                .unwrap()
                .has_focus(),
            "arrow keys must keep focus on the reader"
        );
    }
    let (_, arrows_up) = details(&h);
    assert!(arrows_up.top() >= page_up.top() + 40.0);
    h.frame(vec![key(egui::Key::Home, true)]);
    h.frame(vec![key(egui::Key::Home, false)]);
    assert!((details(&h).1.top() - before.top()).abs() < 1.0);
    h.hover(reader.center(), 0.05);
    h.wheel(-10000.0);
    h.frame(vec![]);
    let (clip, after) = details(&h);
    assert!(
        after.top() < before.top() - 50.0,
        "wheel input must move the actual text"
    );
    assert!(
        after.bottom() <= clip.bottom() + 1.0,
        "the final error line must be reachable"
    );
    h.frame(vec![Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    }]);
    h.frame(vec![Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: Default::default(),
    }]);
    assert!(
        h.app.control_center_open,
        "Escape from details must keep the image workspace open"
    );
    assert_eq!(h.app.controls.view, View::Images);
    h.frame(vec![]);
    assert!(h.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Text(text) if text.galley.text() == "5–7 / 7")));
    assert!(h
        .ctx
        .read_response(Id::new(("card", true, ("image-job-detail", 107u64))))
        .is_some());
    assert_eq!(h.app.image_tools.rows.len(), 9);
    click_control(&mut h, ("image-job-detail", 107u64));
    h.frame(vec![]);
    click_control(&mut h, "image-detail-back");
    h.frame(vec![]);
    assert!(h.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Text(text) if text.galley.text() == "5–7 / 7")));
}

#[test]
fn image_tools_new_real_decode_error_wins_over_copy_feedback_and_keeps_the_draft() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.pet = false;
    let (path, _, _) = fixture();
    drop_into_editor(&mut h, path.clone());
    click_control(&mut h, "image-process");
    let output = finished_output(&mut h);
    let id = h.app.image_tools.rows[0].id;
    h.frame(vec![]);
    click_control(&mut h, ("image-job-action", id));
    h.frame(vec![]);
    click_control(&mut h, "image-result-copy");
    wait_for(&mut h, "copy feedback", |h| {
        !h.app.image_tools.copy_pending()
    });
    let copy_feedback = h
        .app
        .image_tools
        .copy_message(&output.path)
        .unwrap()
        .to_owned();
    let source = h.app.image_tools.source.clone().unwrap();
    let masks = vec![Redaction {
        x: 1,
        y: 2,
        width: 3,
        height: 4,
    }];
    h.app.image_tools.redactions = masks.clone();
    h.app.image_tools.format = OutputFormat::WebP;
    h.app.image_tools.quality = 37;
    let bad = path.parent().unwrap().join("bad.png");
    std::fs::write(&bad, b"this is not an encoded PNG").unwrap();
    h.app.import_image_files(vec![bad]);
    h.frame(vec![]);
    click_control(&mut h, "image-discard-confirm");
    wait_for(&mut h, "the newly imported damaged PNG", |h| {
        h.app.image_tools.message.is_some()
    });
    let error = h.app.image_tools.message.clone().unwrap();
    assert!(
        error.contains("bad.png"),
        "load error must identify the attempted input"
    );
    assert!(std::sync::Arc::ptr_eq(
        h.app.image_tools.source.as_ref().unwrap(),
        &source
    ));
    assert_eq!(h.app.image_tools.redactions, masks);
    assert_eq!(h.app.image_tools.format, OutputFormat::WebP);
    assert_eq!(h.app.image_tools.quality, 37);
    for tab in [
        "image-tab-editor",
        "image-tab-export",
        "image-tab-tasks",
        "image-tab-result",
    ] {
        click_control(&mut h, tab);
        h.frame(vec![]);
        assert!(
            h.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text().starts_with("读取失败")
                && text.galley.text().contains("bad.png"))),
            "{tab} must paint the new error"
        );
        assert_eq!(
            h.app.image_tools.copy_message(&output.path),
            Some(copy_feedback.as_str())
        );
        click_control(&mut h, "image-feedback-detail");
        h.frame(vec![]);
        assert!(h.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == error)));
        click_control(&mut h, "image-detail-back");
        h.frame(vec![]);
    }
    click_control(&mut h, "image-result-copy");
    assert!(
        h.app.image_tools.message.is_none(),
        "a newly started copy replaces the old general feedback"
    );
}
