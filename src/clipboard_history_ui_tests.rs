//! Input regression for clipboard rows shifting underneath an in-progress click.
use super::{ENV_LOCK, H};
use crate::app::SHELF_PAGE;
use eframe::egui::{self, Id};

fn delete_response(h: &H, file: &str) -> egui::Response {
    h.ctx
        .read_response(Id::new(("card", true, ("clip-image-delete", file))))
        .expect("the visible image must expose its own delete control")
}

#[test]
fn clipboard_image_delete_gesture_does_not_transfer_to_a_new_row() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = H::new();
    let data = crate::model::config_dir();
    h.app.settings.pet = false;
    h.app.settings.notifications = false;
    if h.app.market.automatic() {
        h.app.market.toggle_automatic();
    }
    h.app.settings.clipboard_history = true;
    h.app.clipboard.set_enabled(true);
    h.app.show_page(SHELF_PAGE);
    h.app.shelf_tab = 1;
    assert!(h.app.clipboard.record_image(image::RgbaImage::from_pixel(
        12,
        8,
        image::Rgba([220, 35, 60, 255])
    )));
    let a = h.app.clipboard.lock().items[0]
        .image
        .as_ref()
        .unwrap()
        .file
        .clone();
    h.app.clipboard.lock().items[0].at = "09:41".into();
    h.hover(H::local(200.0, 60.0), 0.8);
    h.frame(vec![]);
    let old_point = delete_response(&h, &a).interact_rect.center();
    h.cursor = Some(old_point);
    h.frame(vec![egui::Event::PointerMoved(old_point)]);
    h.frame(vec![egui::Event::PointerButton {
        pos: old_point,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    }]);
    assert_eq!(
        h.app.clipboard.lock().items.len(),
        1,
        "press must not remove the row before release"
    );

    assert!(h.app.clipboard.record_image(image::RgbaImage::from_pixel(
        12,
        8,
        image::Rgba([30, 130, 220, 255])
    )));
    let b = h.app.clipboard.lock().items[0]
        .image
        .as_ref()
        .unwrap()
        .file
        .clone();
    {
        let mut history = h.app.clipboard.lock();
        history.items[0].at = "09:41".into();
        assert_eq!(history.items[0].text,history.items[1].text,"matching dimensions produce the same compatibility text summary");
        assert_eq!(
            history.items[0].at, history.items[1].at,
            "identical minute labels cannot identify images"
        );
    }
    let before = h.app.clipboard.lock().items.clone();
    // Intentionally no intervening layout frame: the insertion happens in the
    // pointer-up frame, while egui still holds the old row's hit rectangles.
    h.frame(vec![egui::Event::PointerButton {
        pos: old_point,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    }]);
    assert_eq!(
        h.app.clipboard.lock().items,
        before,
        "the old gesture must not remove either image"
    );
    assert!(
        !h.app.clipboard.copy_pending(),
        "a shifted delete gesture must not become an image copy"
    );
    assert!(data.join("clipboard-images").join(&a).is_file());
    assert!(data.join("clipboard-images").join(&b).is_file());

    h.frame(vec![]);
    let moved_point = delete_response(&h, &a).interact_rect.center();
    assert!(
        moved_point.y > old_point.y + 15.0,
        "image A must have moved below image B"
    );
    h.click(moved_point);
    let remaining = h.app.clipboard.lock().items.clone();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].image.as_ref().unwrap().file, b);
    assert!(!data.join("clipboard-images").join(&a).exists());
    assert!(data.join("clipboard-images").join(&b).is_file());
    assert!(!h.app.clipboard.copy_pending());
    drop(h);
    std::fs::remove_dir_all(data).unwrap();
}

fn text_gesture_does_not_transfer_to_a_new_row(pin: bool) {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = H::new();
    let data = crate::model::config_dir();
    h.app.settings.pet = false;
    h.app.settings.notifications = false;
    if h.app.market.automatic() {
        h.app.market.toggle_automatic();
    }
    h.app.settings.clipboard_history = true;
    h.app.clipboard.set_enabled(true);
    h.app.show_page(SHELF_PAGE);
    h.app.shelf_tab = 1;
    assert!(h.app.clipboard.record("older text A"));
    h.hover(H::local(200.0, 60.0), 0.8);
    h.frame(vec![]);
    let x = if pin { 332.0 } else { 353.5 };
    let old_point = H::local(x, 44.0);
    h.cursor = Some(old_point);
    h.frame(vec![egui::Event::PointerMoved(old_point)]);
    h.frame(vec![egui::Event::PointerButton {
        pos: old_point,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    }]);
    assert_eq!(h.app.clipboard.lock().items.len(), 1);
    assert!(!h.app.clipboard.lock().items[0].pinned);

    assert!(h.app.clipboard.record("newer text B"));
    let before = h.app.clipboard.lock().items.clone();
    // The insertion and release share a frame, so egui still has A's old hit rectangle.
    h.frame(vec![egui::Event::PointerButton {
        pos: old_point,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    }]);
    assert_eq!(
        h.app.clipboard.lock().items,
        before,
        "the old gesture must not delete or pin the newly inserted text"
    );

    h.frame(vec![]);
    h.click(H::local(x, 66.5));
    let remaining = h.app.clipboard.lock().items.clone();
    assert_eq!(remaining[0].text, "newer text B");
    assert!(!remaining[0].pinned, "B must stay untouched");
    if pin {
        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[1].text, "older text A");
        assert!(remaining[1].pinned, "a fresh click must still pin A");
    } else {
        assert_eq!(remaining.len(), 1, "a fresh click must still delete A");
    }
    drop(h);
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn clipboard_text_delete_gesture_does_not_transfer_to_a_new_row() {
    text_gesture_does_not_transfer_to_a_new_row(false);
}

#[test]
fn clipboard_text_pin_gesture_does_not_transfer_to_a_new_row() {
    text_gesture_does_not_transfer_to_a_new_row(true);
}
