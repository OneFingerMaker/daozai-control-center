use super::*;
use crate::{
    app::{App, Cmd},
    control_center::button,
    paint::{Card, H},
    theme::{self, W},
};
use eframe::egui::{self, Color32, Id, RichText, ScrollArea, Ui, UiBuilder};

impl App {
    pub(crate) fn draw_live_subtitles(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        self.controls.editing = self.subtitles.draw(c, cmds);
    }
}
impl State {
    fn draw(&mut self, c: &Card, cmds: &mut Vec<Cmd>) -> bool {
        let mut editing = false;
        for (index, tab, label) in [
            (0, Tab::Live, "字幕"),
            (1, Tab::Setup, "设置"),
            (2, Tab::Lookup, "查词"),
            (3, Tab::Words, "单词本"),
        ] {
            let label = format!("{}{}", if tab == self.tab { "• " } else { "" }, label);
            if button(
                c,
                43.0 + index as f32 * 85.25,
                40.0,
                77.25,
                &label,
                ("subtitle-tab", index),
                true,
            ) {
                self.tab = tab;
                if tab == Tab::Live {
                    self.follow_latest();
                }
                c.ui.ctx().memory_mut(|memory| {
                    if let Some(id) = memory.focused() {
                        memory.surrender_focus(id);
                    }
                });
            }
        }
        match self.tab {
            Tab::Live => self.draw_live(c, cmds),
            Tab::Setup => editing = self.draw_setup(c, cmds),
            Tab::Lookup => editing = self.draw_lookup(c, cmds),
            Tab::Words => self.draw_words(c),
        }
        if self.running.is_some() {
            let stopping = self
                .running
                .as_ref()
                .is_some_and(|run| run.stopping || run.cancel.load(Ordering::Acquire));
            if button(
                c,
                43.0,
                302.0,
                333.0,
                if stopping {
                    "正在停止并清理…"
                } else {
                    "停止系统声音字幕"
                },
                "subtitle-stop",
                !stopping,
            ) {
                self.stop();
            }
        } else if self.tab == Tab::Live {
            if button(
                c,
                43.0,
                302.0,
                333.0,
                "开始系统声音字幕",
                "subtitle-start",
                !self.pending(),
            ) {
                self.start(c.ui.ctx());
            }
        }
        note(
            c,
            337.0,
            if self
                .running
                .as_ref()
                .is_some_and(|run| run.cancel.load(Ordering::Acquire))
            {
                "系统声音已停止 · 正在清理本机识别与翻译"
            } else if self.running.is_some() {
                "系统声音采集中 · 不采集麦克风 · 切页继续"
            } else {
                "音频本机识别 · 译文来自本机模型 · 不自动监听"
            },
            theme::GRAY,
        );
        if c.live
            && c.ui
                .ctx()
                .data_mut(|data| data.remove_temp::<bool>(Id::new("subtitle-request-focus")))
                .unwrap_or(false)
        {
            cmds.push(Cmd::Focus);
        }
        editing
    }

    fn draw_live(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        let mut ui = panel(c, "subtitle-live", [43.0, 76.0, 333.0, 163.0]);
        ScrollArea::vertical().id_salt("subtitle-live-scroll").auto_shrink([false,false]).show(&mut ui,|ui|{
            wrapped(ui,&self.message,theme::GRAY);
            if self.captions.is_empty(){wrapped(ui,"播放日语音视频后，先显示本机识别的日语，再显示中文翻译。采用短片段识别，延迟取决于模型和电脑速度。",theme::WHITE);}
            else {
                let mut selected=self.selected;
                egui::ComboBox::from_id_salt("subtitle-caption-history").width(ui.available_width()).selected_text(self.selected_caption().map(|caption|format!("{} · {}",caption.received,caption.japanese.chars().take(20).collect::<String>())).unwrap_or_else(||"选择本次字幕".into())).show_ui(ui,|ui|{
                    for caption in self.captions.iter().rev(){ui.selectable_value(&mut selected,Some(caption.id),format!("{} {}",caption.received,caption.japanese.chars().take(24).collect::<String>()));}
                });
                if self.selected!=selected {if let Some(id)=selected {self.select_caption(id);}}
                if let Some(caption)=self.selected_caption(){
                    ui.add_space(5.0);ui.add(egui::Label::new(RichText::new(&caption.japanese).size(13.0*c.s).color(theme::WHITE)).wrap());
                    ui.add_space(5.0);wrapped(ui,if !caption.translation_error.is_empty(){&caption.translation_error}else if caption.chinese.is_empty(){"等待本机中文翻译…"}else{&caption.chinese},if caption.translation_error.is_empty(){theme::CYAN}else{theme::RED});
                    if ui.button("复制日语与译文").clicked(){cmds.push(Cmd::Copy(format!("{}\n{}",caption.japanese,caption.chinese)));}
                }
            }
        });
        let mut words = panel(c, "subtitle-inline-words", [43.0, 246.0, 333.0, 46.0]);
        if self.dictionary.len == 0 {
            wrapped(
                &mut words,
                "点词查词：先到设置加载本地 TSV 词表。不会生成未经词表确认的释义。",
                theme::GRAY,
            );
        } else {
            let mut selected = None;
            ScrollArea::vertical()
                .id_salt("subtitle-inline-word-scroll")
                .show(&mut words, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for lexeme in &self.matches {
                            if ui.button(&lexeme.word).clicked() {
                                selected = Some(lexeme.clone());
                            }
                        }
                    });
                    if self.matches.is_empty() {
                        wrapped(
                            ui,
                            "当前句子没有词表匹配，可到查词页输入词条查询。",
                            theme::GRAY,
                        );
                    }
                });
            if let Some(lexeme) = selected {
                self.query = lexeme.word.clone();
                self.matches = vec![lexeme];
                self.tab = Tab::Lookup;
            }
        }
    }

    fn draw_setup(&mut self, c: &Card, cmds: &mut Vec<Cmd>) -> bool {
        let busy = self.running.is_some() || self.learning.is_some();
        let mut editing = false;
        let mut save = false;
        let mut dictionary = false;
        let mut translation_test = false;
        let mut anki_test_requested = false;
        let mut ui = panel(c, "subtitle-settings", [43.0, 76.0, 333.0, 216.0]);
        ScrollArea::vertical().id_salt("subtitle-settings-scroll").auto_shrink([false,false]).show(&mut ui,|ui|{
            wrapped(ui,"先安装 whisper.cpp 与多语言模型、Ollama 与中日翻译模型；本功能不会下载或安装它们。",theme::GRAY);
            if ui.link("打开 whisper.cpp 官方安装说明").clicked(){cmds.push(Cmd::OpenUrl("https://github.com/ggml-org/whisper.cpp".into()));}
            ui.add_enabled_ui(!busy,|ui|{
                editing|=field(ui,"whisper-cli.exe 完整路径",&mut self.draft.whisper_program,"subtitle-whisper-program");
                editing|=field(ui,"Whisper 多语言模型完整路径",&mut self.draft.whisper_model,"subtitle-whisper-model");
                ui.add(egui::Slider::new(&mut self.draft.segment_seconds,2..=8).text("音频分段（秒）"));
                editing|=field(ui,"本机 Ollama 地址",&mut self.draft.translate_url,"subtitle-translate-url");
                editing|=field(ui,"已安装的中日翻译模型名称",&mut self.draft.translate_model,"subtitle-translate-model");
                wrapped(ui,"只接受本地模型；请在 Ollama 设置 OLLAMA_NO_CLOUD=1 并重启，关闭云端推理。",theme::GRAY);
                translation_test=ui.button("测试本机中文翻译（固定日语短句）").clicked();
                ui.separator();wrapped(ui,"词表格式：UTF-8，每行 词条[TAB]读音[TAB]中文释义。词表匹配不做日语词形还原。",theme::GRAY);
                editing|=field(ui,"本地 TSV 词表路径",&mut self.draft.dictionary_path,"subtitle-dictionary-path");
                dictionary=ui.button("加载本地词表").clicked();
                ui.separator();editing|=field(ui,"本机 AnkiConnect 地址",&mut self.draft.anki_url,"subtitle-anki-url");
                editing|=field(ui,"已有牌组",&mut self.draft.anki_deck,"subtitle-anki-deck");
                editing|=field(ui,"已有笔记类型",&mut self.draft.anki_model,"subtitle-anki-model");
                editing|=field(ui,"正面字段",&mut self.draft.anki_front,"subtitle-anki-front");
                editing|=field(ui,"反面字段",&mut self.draft.anki_back,"subtitle-anki-back");
                anki_test_requested=ui.button("测试 Anki 连接、牌组与字段").clicked();
                save=ui.button("保存字幕配置").clicked();
            });
            wrapped(ui,&self.message,theme::CYAN);
            wrapped(ui,"保存不代表模型或 Anki 已连通。Anki 只在单词本中点击同步时写入，不自动发卡。",theme::GRAY);
        });
        if save {
            match self.draft.save() {
                Ok(()) => {
                    self.config = self.draft.clone();
                    self.message = "字幕配置已保存，尚未验证服务连接".into();
                }
                Err(error) => self.message = error,
            }
        }
        if dictionary {
            let path = self.draft.dictionary_path.clone();
            self.learning(c.ui.ctx(), move || {
                LearningResult::Dictionary(Dictionary::load(&path))
            });
        }
        if translation_test {
            let config = self.draft.clone();
            if config.translate_model.trim().is_empty() {
                self.message = "请先填写已安装的本机翻译模型名称".into();
            } else {
                self.learning(c.ui.ctx(), move || {
                    LearningResult::Translation(translate(
                        &config,
                        "こんにちは。今日はいい天気ですね。",
                        &AtomicBool::new(false),
                    ))
                });
            }
        }
        if anki_test_requested {
            let config = self.draft.clone();
            self.learning(c.ui.ctx(), move || {
                LearningResult::AnkiTest(anki_test(&config))
            });
        }
        editing
    }

    fn draw_lookup(&mut self, c: &Card, _cmds: &mut Vec<Cmd>) -> bool {
        let mut ui = panel(c, "subtitle-lookup", [43.0, 76.0, 333.0, 216.0]);
        let mut editing = false;
        let mut add = None;
        ScrollArea::vertical()
            .id_salt("subtitle-lookup-scroll")
            .auto_shrink([false, false])
            .show(&mut ui, |ui| {
                wrapped(
                    ui,
                    "本机词表查询；点击字幕中的词条可直接查看。",
                    theme::GRAY,
                );
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .id(Id::new("subtitle-query"))
                        .char_limit(500)
                        .desired_width(f32::INFINITY)
                        .hint_text("输入日语词条或短句"),
                );
                editing = response.has_focus();
                if response.gained_focus() {
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(Id::new("subtitle-request-focus"), true));
                }
                if ui.button("查询词表").clicked() {
                    self.matches = self.dictionary.find(&self.query);
                    self.message = if self.dictionary.len == 0 {
                        "尚未加载词表，请到设置选择本机 TSV 词表".into()
                    } else if self.matches.is_empty() {
                        "没有匹配词条；不会用机器生成释义冒充词典".into()
                    } else {
                        format!("找到 {} 个词条", self.matches.len())
                    };
                }
                for lexeme in &self.matches {
                    ui.separator();
                    wrapped(ui, &lexeme.word, theme::CYAN);
                    wrapped(ui, &lexeme.reading, theme::GRAY);
                    wrapped(ui, &lexeme.meaning, theme::WHITE);
                    if ui
                        .button(format!("将“{}”加入单词本", lexeme.word))
                        .clicked()
                    {
                        add = Some(lexeme.clone());
                    }
                }
                wrapped(ui, &self.message, theme::GRAY);
            });
        if let Some(word) = add {
            self.add_word(word);
        }
        editing
    }

    fn draw_words(&mut self, c: &Card) {
        let mut ui = panel(c, "subtitle-wordbook", [43.0, 76.0, 333.0, 216.0]);
        let mut sync = None;
        let mut remove = None;
        ScrollArea::vertical()
            .id_salt("subtitle-wordbook-scroll")
            .auto_shrink([false, false])
            .show(&mut ui, |ui| {
                wrapped(
                    ui,
                    &format!("本机单词本 · {} / 2000", self.words.len()),
                    theme::GRAY,
                );
                if self.words.is_empty() {
                    wrapped(
                        ui,
                        "字幕中点词查看释义，再点击加入单词本。同步只写入设置里已有的 Anki 牌组。",
                        theme::WHITE,
                    );
                }
                self.words_first = self
                    .words_first
                    .min(self.words.len().saturating_sub(1) / 4 * 4);
                let end = (self.words_first + 4).min(self.words.len());
                for word in self
                    .words
                    .iter()
                    .skip(self.words_first)
                    .take(end.saturating_sub(self.words_first))
                {
                    ui.separator();
                    wrapped(
                        ui,
                        &format!("{}  {}", word.lexeme.word, word.lexeme.reading),
                        theme::CYAN,
                    );
                    wrapped(ui, &word.lexeme.meaning, theme::WHITE);
                    if !word.sentence.is_empty() {
                        wrapped(ui, &word.sentence, theme::GRAY);
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                self.learning.is_none() && word.anki_note.is_none(),
                                egui::Button::new("同步到 Anki"),
                            )
                            .clicked()
                        {
                            sync = Some(word.clone());
                        }
                        if let Some(note) = word.anki_note {
                            ui.label(format!("已同步 {note}"));
                        }
                        if ui
                            .add_enabled(self.learning.is_none(), egui::Button::new("移除本机记录"))
                            .clicked()
                        {
                            remove = Some(word.id.clone());
                        }
                    });
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(self.words_first > 0, egui::Button::new("上一页"))
                        .clicked()
                    {
                        self.words_first = self.words_first.saturating_sub(4);
                    }
                    if ui
                        .add_enabled(end < self.words.len(), egui::Button::new("下一页"))
                        .clicked()
                    {
                        self.words_first = end;
                    }
                });
                wrapped(ui, &self.message, theme::GRAY);
            });
        if let Some(word) = sync {
            let id = word.id.clone();
            let config = self.config.clone();
            self.learning(c.ui.ctx(), move || LearningResult::Synced {
                id,
                result: anki_sync(&config, &word),
            });
        }
        if let Some(id) = remove {
            self.words.retain(|word| word.id != id);
            self.words_first = self
                .words_first
                .min(self.words.len().saturating_sub(1) / 4 * 4);
            self.message = match self.save_words() {
                Ok(()) => "已移除本机记录；不会删除 Anki 笔记".into(),
                Err(error) => error,
            };
        }
    }
}

fn panel(c: &Card, id: &str, bounds: [f32; 4]) -> Ui {
    let [x, y, w, h] = bounds;
    let rect = c.rect(x, y, w, h);
    let mut ui = Ui::new(
        c.ui.ctx().clone(),
        Id::new((id, c.live)),
        UiBuilder::new()
            .layer_id(c.painter.layer_id())
            .max_rect(rect)
            .style(c.ui.style().clone()),
    );
    ui.set_clip_rect(rect.intersect(c.painter.clip_rect()));
    ui.set_opacity(c.painter.opacity());
    ui.style_mut().override_font_id = Some(c.font(10.5, W::Regular));
    if !c.live {
        ui.disable();
    }
    ui
}
fn wrapped(ui: &mut Ui, text: &str, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
}
fn field(ui: &mut Ui, label: &str, value: &mut String, id: &str) -> bool {
    wrapped(ui, label, theme::GRAY);
    let response = ui.add(
        egui::TextEdit::singleline(value)
            .id(Id::new(id))
            .char_limit(2048)
            .desired_width(f32::INFINITY),
    );
    if response.gained_focus() {
        ui.ctx()
            .data_mut(|data| data.insert_temp(Id::new("subtitle-request-focus"), true));
    }
    response.has_focus()
}
fn note(c: &Card, y: f32, text: &str, color: Color32) {
    c.text(
        43.0,
        y,
        &c.fit(text, 9.5, W::Regular, 333.0),
        9.5,
        W::Regular,
        color,
        H::Left,
    );
}
