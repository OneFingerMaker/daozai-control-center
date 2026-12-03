//! Island notification records. Entry IDs keep pointer gestures tied to one record.
use crate::{
    app::{App, Cmd},
    control_center::button,
    notification_center::{self, Entry},
    paint::{self, Card, H},
    theme::{self, W},
};
use eframe::egui::{self, Color32, Id, RichText, ScrollArea, UiBuilder};

pub(crate) const HEIGHT: f32 = 350.0;
const PAGE_SIZE: usize = 3;

fn current_click(response: &egui::Response) -> bool {
    response.clicked() && response.interact_pointer_pos().is_none_or(|point| response.interact_rect.contains(point))
}

fn record_button(c: &Card, x: f32, y: f32, w: f32, label: &str, action: &'static str, id: u64, enabled: bool) -> bool {
    let clicked = button(c, x, y, w, label, (action, id), enabled);
    // A received notification can shift an older row in the pointer-up frame.
    clicked && c.ui.ctx().read_response(Id::new(("card", c.live, (action, id))))
        .is_some_and(|response| response.interact_pointer_pos().is_none_or(|point| c.rect(x, y, w, 25.0).contains(point)))
}

fn note(c: &Card, y: f32, text: &str, color: Color32) {
    c.text(43.0, y, &c.fit(text, 10.0, W::Regular, 333.0), 10.0, W::Regular, color, H::Left);
    c.hit(43.0, y - 12.0, 333.0, 16.0, ("notification-note", y.to_bits()))
        .on_hover_text(text);
}

fn received(now: f64, at: f64) -> String {
    let seconds = (now - at).max(0.0) as u64;
    if seconds < 60 {
        crate::tr!("刚刚", "Just now").into()
    } else if seconds < 3600 {
        let minutes = seconds / 60;
        crate::tr!("{minutes} 分钟前", "{minutes} min ago";)
    } else {
        let hours = seconds / 3600;
        crate::tr!("{hours} 小时前", "{hours} h ago";)
    }
}

impl App {
    fn notification_source_filter(&mut self, c: &Card) {
        let groups = self.notification_center.source_groups();
        let mut filter = self.notification_center.filter.clone();
        if filter.as_ref().is_some_and(|key| !groups.iter().any(|group| &group.0 == key)) {
            filter = None;
        }
        let name = filter.as_ref().and_then(|key| groups.iter().find(|group| &group.0 == key))
            .map(|group| group.1.as_str()).unwrap_or(crate::tr!("全部来源", "All sources"));
        let selected = crate::tr!("来源：{name}", "Source: {name}";);
        let rect = c.rect(43.0, 76.0, 271.0, 25.0);
        let mut ui = egui::Ui::new(
            c.ui.ctx().clone(),
            Id::new(("notification-filter-ui", c.live)),
            UiBuilder::new().layer_id(c.painter.layer_id()).max_rect(rect).style(c.ui.style().clone()),
        );
        ui.set_clip_rect(c.painter.clip_rect());
        ui.set_opacity(c.painter.opacity());
        ui.spacing_mut().button_padding = egui::vec2(8.0, 4.0) * c.s;
        ui.style_mut().override_font_id = Some(c.font(11.0, W::Regular));
        if !c.live { ui.disable(); }
        let response = egui::ComboBox::from_id_salt(("notification-source", c.live))
            .width(rect.width())
            .height(180.0 * c.s)
            .wrap_mode(egui::TextWrapMode::Truncate)
            .selected_text(c.fit(&selected, 11.0, W::Regular, 239.0))
            .show_ui(&mut ui, |ui| {
                ui.selectable_value(&mut filter, None, crate::tr!("全部来源", "All sources"));
                for (key, name, count) in &groups {
                    let label = format!("{name} ({count})");
                    ui.push_id(format!("{key:?}"), |ui| {
                        ui.selectable_value(&mut filter, Some(key.clone()), c.fit(&label, 11.0, W::Regular, 239.0))
                            .on_hover_text(label);
                    });
                }
            });
        response.response.on_hover_text(selected);
        if c.live && filter != self.notification_center.filter {
            self.notification_center.set_filter(filter);
        }
    }

    fn notification_record_row(&mut self, c: &Card, entry: &Entry, y: f32, cmds: &mut Vec<Cmd>) {
        let id = entry.id;
        let response = c.hit(43.0, y, 242.0, 56.0, ("notification-row", id))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!("{}\n{}\n{}", entry.alert.display_title(), notification_center::source_label(&entry.alert),
                crate::tr!("打开通知详情", "Open notification details")));
        paint::card_surface_interactive(c,
            egui::Rect::from_min_size(egui::pos2(43.0, y), egui::vec2(333.0, 56.0)),
            9.0, None, &response);
        if !entry.read {
            c.painter.circle_filled(c.pos(50.0, y + 15.0), 2.0 * c.s, theme::CYAN);
        }
        let title = entry.alert.display_title();
        c.text(57.0, y + 19.0, &c.fit(title, 12.0, W::Semibold, 217.0), 12.0, W::Semibold, theme::WHITE, H::Left);
        c.text(57.0, y + 36.0, &c.fit(&entry.alert.display_body(), 10.0, W::Regular, 218.0), 10.0, W::Regular, theme::GRAY, H::Left);
        let meta = format!("{} · {}", notification_center::source_label(&entry.alert), received(self.t, entry.received_at));
        c.text(57.0, y + 50.0, &c.fit(&meta, 8.5, W::Regular, 218.0), 8.5, W::Regular, theme::DIM, H::Left);
        if self.notification_code_ready(id) {
            if record_button(c, 290.0, y + 5.0, 77.0, crate::tr!("复制验证码", "Copy code"), "notification-row-copy", id, true) {
                self.copy_notification_code(id, cmds);
            }
        } else if record_button(c, 290.0, y + 5.0, 77.0,
            if entry.read { crate::tr!("已读", "Read") } else { crate::tr!("标为已读", "Mark read") },
            "notification-read", id, !entry.read) {
            self.notification_center.mark_read(id);
        }
        if record_button(c, 290.0, y + 31.0, 77.0, crate::tr!("详情", "Details"), "notification-details", id, true)
            || c.live && current_click(&response) {
            self.notification_center.selected = Some(id);
            self.notification_center.message.clear();
        }
    }

    fn notification_record_detail(&mut self, c: &Card, entry: &Entry, cmds: &mut Vec<Cmd>) {
        let id = entry.id;
        let meta = format!("{} · {}", notification_center::source_label(&entry.alert), received(self.t, entry.received_at));
        note(c, 87.0, &meta, theme::GRAY);
        let title = entry.alert.display_title();
        c.text(43.0, 110.0, &c.fit(title, 13.0, W::Semibold, 333.0), 13.0, W::Semibold, theme::WHITE, H::Left);
        c.hit(43.0, 94.0, 333.0, 21.0, ("notification-detail-title", id)).on_hover_text(title);
        let rect = c.rect(43.0, 120.0, 333.0, 126.0);
        paint::card_surface(c,
            egui::Rect::from_min_size(egui::pos2(43.0, 120.0), egui::vec2(333.0, 126.0)),
            8.0, None);
        let mut ui = egui::Ui::new(
            c.ui.ctx().clone(),
            Id::new(("notification-detail-ui", id, c.live)),
            UiBuilder::new().layer_id(c.painter.layer_id()).max_rect(rect.shrink(8.0 * c.s)).style(c.ui.style().clone()),
        );
        ui.set_clip_rect(rect.intersect(c.painter.clip_rect()));
        ui.set_opacity(c.painter.opacity());
        if !c.live { ui.disable(); }
        ScrollArea::vertical().id_salt(("notification-detail-scroll", id, c.live))
            .auto_shrink([false, false]).max_height(rect.height() - 16.0 * c.s)
            .show(&mut ui, |ui| {
                ui.add(egui::Label::new(RichText::new(crate::rtl_text::display(&entry.alert.display_body()).into_owned())
                    .font(c.font(11.0, W::Regular)).color(theme::WHITE)).wrap());
            });
        let copy = self.notification_code_ready(id);
        let code_label = if copy { crate::tr!("复制验证码", "Copy code") }
            else { self.notification_code_status(id).unwrap_or(crate::tr!("无验证码", "No code")) };
        if button(c, 43.0, 255.0, 135.0, &c.fit(code_label, 11.0, W::Semibold, 119.0), ("notification-copy", id), copy) {
            self.copy_notification_code(id, cmds);
        }
        if !copy {
            c.hit(43.0, 255.0, 135.0, 25.0, ("notification-code-status", id)).on_hover_text(code_label);
        }
        if button(c, 186.0, 255.0, 89.0, crate::tr!("查看", "View"), ("notification-view", id), self.notification_item_actionable(id)) {
            self.open_notification_item(id, cmds);
        }
        if button(c, 283.0, 255.0, 93.0, crate::tr!("删除记录", "Delete"), ("notification-delete", id), true) {
            self.notification_center.remove(id);
        }
        if button(c, 43.0, 289.0, 162.0,
            if entry.read { crate::tr!("已读", "Read") } else { crate::tr!("标为已读", "Mark read") },
            ("notification-detail-read", id), !entry.read) {
            self.notification_center.mark_read(id);
        }
        if button(c, 213.0, 289.0, 163.0, crate::tr!("返回列表", "Back to list"), "notification-list", true) {
            self.notification_center.selected = None;
        }
    }

    pub(crate) fn draw_notification_center(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        self.controls.editing = false;
        self.notification_center.expire(self.t);
        let unread = self.notification_center.entries.iter().filter(|entry| !entry.read).count();
        let count = self.notification_center.entries.len();
        note(c, 57.0, &crate::tr!("{unread} 条未读 / 共 {count} 条", "{unread} unread / {count} records";), theme::GRAY);
        let quiet = self.notification_center.dnd;
        if button(c, 252.0, 40.0, 124.0,
            if quiet { crate::tr!("岛内勿扰 · 开", "Quiet · On") } else { crate::tr!("岛内勿扰 · 关", "Quiet · Off") },
            "notification-dnd", true) {
            self.set_notification_dnd(!quiet);
        }
        let selected = self.notification_center.selected.and_then(|id| self.notification_center.find(id)).cloned();
        if let Some(entry) = selected {
            self.notification_record_detail(c, &entry, cmds);
        } else {
            self.notification_center.selected = None;
            self.notification_source_filter(c);
            if button(c, 322.0, 76.0, 54.0, crate::tr!("清空", "Clear"), "notification-clear", count > 0) {
                self.notification_center.clear();
            }
            let filter = self.notification_center.filter.as_ref();
            let entries: Vec<Entry> = self.notification_center.entries.iter()
                .filter(|entry| filter.is_none_or(|key| notification_center::source_key(&entry.alert) == *key))
                .cloned().collect();
            let max_first = entries.len().saturating_sub(1) / PAGE_SIZE * PAGE_SIZE;
            let first = (self.notification_center.first / PAGE_SIZE * PAGE_SIZE).min(max_first);
            self.notification_center.first = first;
            for (row, entry) in entries.iter().skip(first).take(PAGE_SIZE).enumerate() {
                self.notification_record_row(c, entry, 108.0 + row as f32 * 58.0, cmds);
            }
            if entries.is_empty() {
                note(c, 161.0, crate::tr!("暂无通知记录", "No notification records"), theme::WHITE);
                note(c, 184.0, crate::tr!("新通知会在这里保留，勿扰时也可查看", "New alerts appear here, including in Quiet mode."), theme::GRAY);
            }
            if button(c, 43.0, 285.0, 95.0, crate::tr!("上一页", "Previous"), "notification-previous", first > 0) {
                self.notification_center.first = first.saturating_sub(PAGE_SIZE);
            }
            c.text(209.5, 302.0, &format!("{} / {}", first / PAGE_SIZE + 1, ((entries.len() + PAGE_SIZE - 1) / PAGE_SIZE).max(1)),
                10.0, W::Regular, theme::GRAY, H::Center);
            if button(c, 281.0, 285.0, 95.0, crate::tr!("下一页", "Next"), "notification-next", first < max_first) {
                self.notification_center.first = first + PAGE_SIZE;
            }
        }
        if !self.notification_center.message.is_empty() {
            note(c, 330.0, &self.notification_center.message, theme::CYAN);
        } else {
            note(c, 330.0, crate::tr!("岛内勿扰只暂停弹出，记录继续保留", "Quiet stops island popups; records stay here."), theme::DIM);
        }
    }
}
