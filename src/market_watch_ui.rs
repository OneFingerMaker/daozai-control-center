//! Compact, read-only market page. Prices and curves come only from State.
use crate::{
    app::{App, Cmd},
    control_center::button,
    market_watch::{Point, Quote},
    paint::{Card, H},
    theme::{self, W},
};
use eframe::egui::{self, Color32, Id, RichText, ScrollArea, UiBuilder};

fn line(c: &Card, y: f32, text: &str, color: Color32) {
    c.text(
        43.0,
        y,
        &c.fit(text, 10.0, W::Regular, 333.0),
        10.0,
        W::Regular,
        color,
        H::Left,
    );
    crate::quota_ui::bar_tooltip(
        c.hit(43.0, y - 12.0, 333.0, 16.0, ("market-note", y.to_bits())),
        text.into(),
    );
}
fn amount(n: f64) -> String {
    if n.abs() >= 10000.0 {
        format!("{n:.1}")
    } else {
        format!("{n:.2}")
    }
}
fn change_color(change: f64) -> Color32 {
    if change > 0.0 {
        theme::RED
    } else if change < 0.0 {
        theme::GREEN
    } else {
        theme::GRAY
    }
}
fn clock(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}
fn quote_clock(quote: &Quote) -> String {
    let us = quote.code.starts_with("us");
    chrono::NaiveDateTime::parse_from_str(
        &quote.source_time,
        if us {
            "%Y-%m-%d %H:%M:%S"
        } else {
            "%Y%m%d%H%M%S"
        },
    )
    .map(|at| {
        format!(
            "{} {}",
            at.format("%m-%d %H:%M:%S"),
            if us { crate::tr!("美东", "ET") } else { crate::tr!("北京", "Beijing") }
        )
    })
    .unwrap_or_else(|_| quote.source_time.clone())
}

fn chart(c: &Card, quote: &Quote) {
    let rect = c.rect(43.0, 228.0, 333.0, 62.0);
    c.painter
        .rect_filled(rect, 5.0 * c.s, Color32::from_white_alpha(7));
    if quote.points.is_empty() {
        c.centered_text(
            209.5,
            259.0,
            crate::tr!("源站尚无同日分时数据", "No same-day chart data yet"),
            10.0,
            W::Regular,
            theme::GRAY,
            H::Center,
        );
        return;
    }
    let min = quote
        .points
        .iter()
        .map(|p| p.price)
        .fold(quote.previous, f64::min);
    let max = quote
        .points
        .iter()
        .map(|p| p.price)
        .fold(quote.previous, f64::max);
    let span = (max - min).max(quote.price.abs() * 0.002).max(0.01);
    let lower = (min + max - span) / 2.0;
    let first = quote.points.first().unwrap().minute;
    let last = quote.points.last().unwrap().minute;
    let point = |p: &Point| {
        egui::pos2(
            rect.left()
                + 4.0 * c.s
                + (p.minute - first) as f32 / (last - first).max(1) as f32
                    * (rect.width() - 8.0 * c.s),
            rect.bottom()
                - 4.0 * c.s
                - ((p.price - lower) / span) as f32 * (rect.height() - 8.0 * c.s),
        )
    };
    let previous = rect.bottom()
        - 4.0 * c.s
        - ((quote.previous - lower) / span) as f32 * (rect.height() - 8.0 * c.s);
    c.painter.line_segment(
        [
            egui::pos2(rect.left(), previous),
            egui::pos2(rect.right(), previous),
        ],
        egui::Stroke::new(0.5 * c.s, theme::DIM),
    );
    let color = change_color(quote.change);
    for pair in quote.points.windows(2) {
        if pair[1].minute - pair[0].minute <= 5 {
            c.painter.line_segment(
                [point(&pair[0]), point(&pair[1])],
                egui::Stroke::new(1.4 * c.s, color),
            );
        }
    }
    c.painter
        .circle_filled(point(quote.points.last().unwrap()), 2.1 * c.s, color);
    c.text(
        43.0,
        303.0,
        &crate::tr!(
            "{} {}—{} · {} 点", "{} {}–{} · {} points";
            quote.day,
            clock(first),
            clock(last),
            quote.points.len()
        ),
        9.0,
        W::Regular,
        theme::GRAY,
        H::Left,
    );
}

impl App {
    pub(crate) fn draw_market_watch(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        let input_rect = c.rect(43.0, 40.0, 221.0, 25.0);
        let mut input_ui = egui::Ui::new(
            c.ui.ctx().clone(),
            Id::new(("market-input-ui", c.live)),
            UiBuilder::new()
                .layer_id(c.painter.layer_id())
                .max_rect(input_rect)
                .style(c.ui.style().clone()),
        );
        input_ui.set_clip_rect(input_rect);
        input_ui.set_opacity(c.painter.opacity());
        if !c.live {
            input_ui.disable();
        }
        let input = input_ui.put(
            input_rect,
            egui::TextEdit::singleline(&mut self.market.input)
                .id(Id::new("market-symbol-input"))
                .font(c.font(11.0, W::Regular))
                .hint_text("sh600519 / sz000001 / AAPL")
                .char_limit(24),
        );
        if c.live {
            self.controls.editing = input.has_focus();
            if input.gained_focus() {
                cmds.push(Cmd::Focus);
            }
        }
        let enter = c.live
            && input.has_focus()
            && c.ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        if button(c, 272.0, 40.0, 104.0, crate::tr!("添加自选", "Add symbol"), "market-add", true) || enter {
            self.market.add();
        }
        let automatic = self.market.automatic();
        if button(
            c,
            43.0,
            75.0,
            162.0,
            if automatic {
                crate::tr!("自动刷新 · 开", "Auto refresh · On")
            } else {
                crate::tr!("自动刷新 · 关", "Auto refresh · Off")
            },
            "market-auto",
            true,
        ) {
            self.market.toggle_automatic();
        }
        let cooldown = self.market.cooldown();
        let busy = self.market.busy();
        let refresh = if busy {
            crate::tr!("刷新中…", "Refreshing…").into()
        } else if cooldown > 0 {
            crate::tr!("{cooldown} 秒后可刷新", "Refresh in {cooldown}s";)
        } else {
            crate::tr!("刷新行情", "Refresh quotes").into()
        };
        if button(
            c,
            213.0,
            75.0,
            163.0,
            &refresh,
            "market-refresh",
            !busy && cooldown == 0,
        ) {
            self.market.refresh(c.ui.ctx());
        }
        let (status, has_error) = self.market.status();
        line(
            c,
            119.0,
            &status,
            if has_error { theme::RED } else { theme::GRAY },
        );
        let list_rect = c.rect(43.0, 128.0, 333.0, 58.0);
        let mut list = egui::Ui::new(
            c.ui.ctx().clone(),
            Id::new(("market-watch-list", c.live)),
            UiBuilder::new()
                .layer_id(c.painter.layer_id())
                .max_rect(list_rect)
                .style(c.ui.style().clone()),
        );
        list.set_clip_rect(list_rect);
        list.set_opacity(c.painter.opacity());
        list.style_mut().override_font_id = Some(c.font(10.5, W::Regular));
        if !c.live {
            list.disable();
        }
        let symbols = self.market.symbols().to_vec();
        let selected = self.market.selected().to_owned();
        let mut select = None;
        ScrollArea::vertical()
            .id_salt("market-watch-scroll")
            .max_height(list_rect.height())
            .auto_shrink([false, false])
            .show(&mut list, |ui| {
                if symbols.is_empty() {
                    ui.label(
                        RichText::new(crate::tr!("添加沪深代码或美股 ticker，开始查看行情", "Add a China stock code or US ticker.")).color(theme::GRAY),
                    );
                }
                for code in symbols {
                    let label = self
                        .market
                        .quotes
                        .get(&code)
                        .map(|q| format!("{}  {}  {}", q.name, code, amount(q.price)))
                        .unwrap_or_else(|| crate::tr!("{code}  尚无行情", "{code}  No quote yet";));
                    if ui
                        .add(
                            egui::Button::new(RichText::new(label).color(theme::WHITE))
                                .selected(selected == code)
                                .frame(selected == code)
                                .min_size(egui::vec2(315.0 * c.s, 18.0 * c.s)),
                        )
                        .clicked()
                    {
                        select = Some(code);
                    }
                }
            });
        if let Some(code) = select {
            self.market.select(&code);
        }
        let selected = self.market.selected().to_owned();
        if let Some(quote) = self.market.quotes.get(&selected).cloned() {
            c.text(
                43.0,
                210.0,
                &format!(
                    "{} {}  {:+.2} ({:+.2}%)",
                    amount(quote.price),
                    quote.currency,
                    quote.change,
                    quote.percent
                ),
                15.0,
                W::Semibold,
                change_color(quote.change),
                H::Left,
            );
            let status = format!(
                "{} · {} · {}",
                quote_clock(&quote),
                quote.market_status_label(),
                quote.freshness(chrono::Utc::now().timestamp())
            );
            line(c, 224.0, &status, theme::GRAY);
            chart(c, &quote);
        } else {
            line(c, 210.0, crate::tr!("尚无真实行情，点击刷新获取", "No quote yet. Click Refresh quotes."), theme::GRAY);
        }
        if button(
            c,
            43.0,
            306.0,
            130.0,
            crate::tr!("移除当前自选", "Remove symbol"),
            "market-remove",
            !selected.is_empty(),
        ) {
            self.market.remove_selected();
        }
        c.text(
            376.0,
            319.0,
            &c.fit(self.market.source_label(), 9.0, W::Regular, 185.0),
            9.0,
            W::Regular,
            theme::GRAY,
            H::Right,
        );
        c.text(
            376.0,
            331.0,
            crate::tr!("只读查看 · 不提供交易", "Read only · No trading"),
            8.5,
            W::Regular,
            theme::GRAY,
            H::Right,
        );
    }
}
