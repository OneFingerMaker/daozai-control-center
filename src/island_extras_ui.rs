use crate::{
    app::{App, SHELF_PAGE},
    control_center::button,
    island_interaction::OpenMode,
    paint::{Card, H},
    system_controls::View,
    theme::{self, W},
};
use eframe::egui::{self, Color32};

impl App {
    pub(crate) fn draw_island_extras(&mut self, c: &Card) {
        for (index, title, caption, id, view) in [
            (
                0,
                "灵动交互",
                "展开方式、液态拖动、按压反馈与主题",
                "extras-interaction",
                Some(View::Interaction),
            ),
            (
                1,
                "剪贴板历史",
                "文字和图片，点击取回、固定常用内容",
                "extras-clipboard",
                None,
            ),
            (
                2,
                "自选行情",
                "A 股 / 美股、最近行情与同日分时",
                "extras-market",
                Some(View::Market),
            ),
            (
                3,
                "日语字幕与单词本",
                "系统声音、本机识别翻译、单词与 Anki",
                "extras-subtitles",
                Some(View::Subtitles),
            ),
        ] {
            let y = 52. + index as f32 * 57.;
            let response = c
                .hit(43., y, 333., 49., id)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            c.fill(
                43.,
                y,
                333.,
                49.,
                10.,
                Color32::from_white_alpha(if response.hovered() { 31 } else { 18 }),
            );
            c.text(56., y + 20., title, 13., W::Semibold, theme::WHITE, H::Left);
            c.text(56., y + 38., caption, 10., W::Regular, theme::GRAY, H::Left);
            crate::paint::chevron(
                c,
                357.,
                y + 24.,
                1.,
                if response.hovered() { 1. } else { 0. },
                0.,
            );
            if c.live && response.clicked() {
                if let Some(view) = view {
                    self.controls.show(view);
                } else {
                    self.show_page(SHELF_PAGE);
                    self.shelf_tab = 1;
                }
            }
        }
        c.text(
            43.,
            304.,
            "原有播放、天气、通知与系统控制继续使用原入口",
            10.,
            W::Regular,
            theme::GRAY,
            H::Left,
        );
    }

    pub(crate) fn draw_island_interaction(&mut self, c: &Card) {
        c.text(
            43.,
            53.,
            "展开方式",
            11.,
            W::Semibold,
            theme::WHITE,
            H::Left,
        );
        for (i, mode) in OpenMode::ALL.into_iter().enumerate() {
            let label = format!(
                "{}{}",
                if self.interaction.config.mode == mode {
                    "• "
                } else {
                    ""
                },
                mode.label()
            );
            if button(
                c,
                43. + i as f32 * 113.,
                65.,
                107.,
                &label,
                ("island-mode", i),
                true,
            ) {
                self.interaction.set_mode(mode, self.open);
            }
        }
        c.text(
            43.,
            109.,
            "双击展开面板中间的拖动把手，可暂停自动展开",
            10.,
            W::Regular,
            theme::GRAY,
            H::Left,
        );
        c.text(
            43.,
            124.,
            "暂停后点击岛旁的“恢复”，原有按钮操作照常",
            10.,
            W::Regular,
            theme::GRAY,
            H::Left,
        );
        for (y, label, on, id) in [
            (
                140.,
                "液态拖动",
                self.interaction.config.liquid_drag,
                "island-liquid-toggle",
            ),
            (
                172.,
                "表情按压反馈",
                self.interaction.config.press_feedback,
                "island-press-toggle",
            ),
        ] {
            c.text(43., y + 17., label, 11., W::Semibold, theme::WHITE, H::Left);
            if button(
                c,
                284.,
                y,
                92.,
                if on { "已开启" } else { "已关闭" },
                id,
                true,
            ) {
                if id == "island-liquid-toggle" {
                    self.interaction.config.liquid_drag = !on;
                } else {
                    self.interaction.config.press_feedback = !on;
                }
                self.interaction.save();
            }
        }
        c.text(43., 217., "主题", 11., W::Semibold, theme::WHITE, H::Left);
        for (i, skin) in crate::model::Skin::ALL.into_iter().enumerate() {
            let label = format!(
                "{}{}",
                if self.settings.skin == skin {
                    "• "
                } else {
                    ""
                },
                skin.label()
            );
            if button(
                c,
                43. + (i % 3) as f32 * 113.,
                228. + (i / 3) as f32 * 32.,
                107.,
                &label,
                ("island-skin", i),
                true,
            ) {
                self.settings.skin = skin;
                self.settings.save();
            }
        }
        let message = if self.interaction.message.is_empty() {
            "动效遵循系统动画设置，继续按所选帧率按需刷新"
        } else {
            &self.interaction.message
        };
        c.text(
            43.,
            311.,
            &c.fit(message, 10., W::Regular, 333.),
            10.,
            W::Regular,
            theme::GRAY,
            H::Left,
        );
        c.text(
            43.,
            328.,
            "形状、大小与毛玻璃细节仍可在原外观设置调整",
            9.5,
            W::Regular,
            theme::GRAY,
            H::Left,
        );
    }
}
