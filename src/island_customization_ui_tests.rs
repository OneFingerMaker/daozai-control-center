use super::*;
use crate::app::{CONTROL_CENTER_PAGE, FOCUS_PAGE, MUSIC_PAGE, SHELF_PAGE, WATER_PAGE};
use crate::model::{Settings, Skin};
use crate::system_controls::View;

fn settings_frame(h: &mut H, size: Vec2, events: Vec<egui::Event>) -> egui::FullOutput {
    h.ctx.set_embed_viewports(false);
    h.t += 1.0 / 60.0;
    let time = Some(h.t);
    let output = std::sync::Arc::new(Mutex::new(None));
    let capture = output.clone();
    egui::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
        let id = viewport.ids.this;
        let raw = egui::RawInput {
            viewport_id: id, time, events: events.clone(),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            viewports: [(id, egui::ViewportInfo { native_pixels_per_point: Some(1.0), ..Default::default() })].into_iter().collect(),
            ..Default::default()
        };
        *capture.lock().unwrap() = Some(ctx.run(raw, |ctx| (viewport.viewport_ui_cb)(ctx)));
    });
    let _ = h.ctx.run(egui::RawInput { time, ..Default::default() }, |ctx| h.app.settings_ui(ctx, false));
    let result = output.lock().unwrap().take().unwrap();
    result
}

fn text_position(output: &egui::FullOutput, label: &str) -> Pos2 {
    output.shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(text) if text.galley.text() == label => {
            let p = text.visual_bounding_rect().center();
            (p.x > 180.0 && shape.clip_rect.contains(p)).then_some(p)
        }
        _ => None,
    }).unwrap_or_else(|| panic!("Missing visible setting: {label}"))
}

fn click_setting(h: &mut H, size: Vec2, label: &str) {
    let output=settings_frame(h,size,vec![]);
    let position=text_position(&output,label);
    for pressed in [true,false] {
        settings_frame(h,size,vec![
            egui::Event::PointerMoved(position),
            egui::Event::PointerButton{pos:position,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()},
        ]);
    }
}

#[test]
fn appearance_interaction_modes_persist_from_native_settings() {
    use crate::island_interaction::{Config,OpenMode};
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.app.settings_tab=crate::extras::SETTINGS_TAB_APPEARANCE;
    h.app.open_settings();
    h.app.interaction.config.liquid_drag=false;
    h.app.interaction.config.press_feedback=false;
    h.app.interaction.save();
    let pages=h.app.settings.visible_pages;
    let order=h.app.settings.page_order;
    let size=egui::vec2(600.0,450.0);
    for _ in 0..3 {settings_frame(&mut h,size,vec![]);}
    for mode in [OpenMode::Click,OpenMode::Always,OpenMode::Hover] {
        click_setting(&mut h,size,mode.label());
        assert_eq!(h.app.interaction.config.mode,mode);
        let saved:Config=serde_json::from_slice(&std::fs::read(crate::model::config_dir().join("island-interaction.json")).unwrap()).unwrap();
        assert_eq!(saved.mode,mode);
        assert!(!saved.liquid_drag && !saved.press_feedback,"Changing a mode preserves motion preferences");
    }

    h.app.interaction.pause();
    for _ in 0..3 {settings_frame(&mut h,size,vec![]);}
    assert!(h.app.interaction.paused,"Rendering settings must not resume a paused island");
    click_setting(&mut h,size,OpenMode::Hover.label());
    assert!(h.app.interaction.paused,"Clicking the selected mode keeps the explicit pause");
    click_setting(&mut h,size,"恢复展开");
    assert!(h.app.open && !h.app.interaction.paused);
    click_setting(&mut h,size,"暂停展开");
    assert!(!h.app.open && h.app.interaction.paused);
    h.hover(Pos2::new(WIN_W/2.0,12.0),1.0);
    assert!(!h.app.open,"Pause clears the temporary open period from the Resume action");
    assert_eq!(h.app.settings.visible_pages,pages);
    assert_eq!(h.app.settings.page_order,order);
    let restarted=App::new(&egui::Context::default(),Options{fetch_lyrics:false,pet_idle:1e9});
    assert_eq!(restarted.interaction.config.mode,OpenMode::Hover);
    assert!(!restarted.interaction.config.liquid_drag && !restarted.interaction.config.press_feedback);
}

#[test]
fn appearance_interaction_controls_fit_minimum_settings_size_in_both_languages() {
    use crate::locale::Language;
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    for language in [Language::Chinese,Language::English] {
        let mut h=H::new();
        crate::locale::set(language);
        h.app.settings.language=language;
        h.app.settings_tab=crate::extras::SETTINGS_TAB_APPEARANCE;
        h.app.open_settings();
        let size=egui::vec2(600.0,450.0);
        for _ in 0..3 {settings_frame(&mut h,size,vec![]);}
        let output=settings_frame(&mut h,size,vec![]);
        let labels=if language==Language::English {
            ["Island Interaction","Hover to open","Click to open","Keep open","Pause opening","Advanced"]
        } else {
            ["灵动交互","悬停展开","点击展开","保持展开","暂停展开","高级"]
        };
        for label in labels {
            assert!(output.shapes.iter().any(|shape|match &shape.shape {
                egui::Shape::Text(text) if text.galley.text()==label=>{
                    let rect=text.visual_bounding_rect();
                    rect.left()>180.0 && rect.right()<=600.0 && shape.clip_rect.contains_rect(rect)
                }
                _=>false,
            }),"{language:?} interaction setting must remain fully visible: {label}");
        }
    }
    crate::locale::set(Language::Chinese);
}

#[test]
fn retired_modules_stay_unavailable_after_loading_legacy_settings() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    let profile = crate::model::config_dir();
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(profile.join("settings.txt"), "visible_pages=01100000000\nhidden_settings_pages=00000000000\npage_order=2,1,0,3,4,5,6,7,8,9,10\nskin=cream\n").unwrap();
    let settings = Settings::load();
    assert_eq!(settings.skin, Skin::Cream, "Keep an explicitly chosen legacy skin");
    for page in [FOCUS_PAGE, WATER_PAGE] {
        assert!(!settings.visible_pages[page]);
        assert!(settings.hidden_settings_pages[page]);
    }
    assert!(settings.visible_pages[CONTROL_CENTER_PAGE]);
    h.app = App::new(&h.ctx, Options { fetch_lyrics: false, pet_idle: 1e9 });
    assert_eq!(h.app.page(), CONTROL_CENTER_PAGE);
    for page in [FOCUS_PAGE, WATER_PAGE] {
        h.app.set_page_visible(page, true);
        assert!(!h.app.module_on(page));
        h.app.show_page(page);
        assert_eq!(h.app.page(), CONTROL_CENTER_PAGE);
        assert_eq!(h.app.settings_tab, crate::extras::SETTINGS_TAB_PAGES);
    }
    h.app.pomo.running = true;
    h.app.pomo.remaining = 0.001;
    h.app.last_reminder = -10000.0;
    h.app.sit_start = -10000.0;
    h.frame(vec![]);
    assert!(!h.app.pomo.running);
    assert!(h.app.health_badges().is_empty());
    assert!(h.app.history.is_empty(), "Retired features must not issue background alerts");
    let legacy = "1,9,0,5,2,6,7,10,11";
    let order = crate::bar_layout::ResidentItem::parse_order(legacy);
    assert_eq!(order.len(), 9);
    assert_eq!(order.last(), Some(&crate::bar_layout::IMAGE_TASKS.into()));
    assert!(!order.contains(&crate::bar_layout::FOCUS.into()));
    let saved=order.iter().map(crate::bar_layout::ResidentItem::key).collect::<Vec<_>>().join(",");
    assert_eq!(crate::bar_layout::ResidentItem::parse_order(&saved),order);
}

#[test]
fn feature_pages_reorder_with_arrows_and_preserve_order_after_restart() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings_tab = crate::extras::SETTINGS_TAB_PAGES;
    h.app.open_settings();
    let size = egui::vec2(690.0, 1500.0);
    for _ in 0..3 { settings_frame(&mut h, size, vec![]); }
    let original = settings_frame(&mut h, size, vec![]);
    for forbidden in ["专注", "健康", "专注与健康", "番茄钟与休息计时", "喝水与久坐提醒"] {
        assert!(!original.shapes.iter().any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()==forbidden)));
    }
    let shelf = text_position(&original,"临时收纳文件位置");
    let arrow = original.shapes.iter().filter_map(|shape| match &shape.shape {
        egui::Shape::Text(text) if text.galley.text()=="↑" => {
            let p=text.visual_bounding_rect().center();
            (p.x>180.0 && (p.y-shelf.y).abs()<20.0 && shape.clip_rect.contains(p)).then_some(p)
        }
        _=>None,
    }).min_by(|a,b|(a.y-shelf.y).abs().total_cmp(&(b.y-shelf.y).abs())).unwrap();
    for pressed in [true,false] {
        settings_frame(&mut h,size,vec![egui::Event::PointerMoved(arrow),egui::Event::PointerButton{pos:arrow,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()}]);
    }
    let order = h.app.settings.page_order;
    assert!(order.iter().position(|&p|p==SHELF_PAGE)<order.iter().position(|&p|p==MUSIC_PAGE));
    assert!(order.contains(&CONTROL_CENTER_PAGE));
    let loaded=Settings::load();
    assert_eq!(loaded.page_order,order);
    h.app = App::new(&h.ctx,Options{fetch_lyrics:false,pet_idle:1e9});
    assert_eq!(h.app.page(),SHELF_PAGE);
    h.app.show_page(MUSIC_PAGE);
    h.hover(H::local(220.0,60.0),0.8);
    h.click(H::local(21.0,68.0));
    assert_eq!(h.app.page(),SHELF_PAGE,"Island navigation must follow the saved settings order");
}

#[test]
fn sorted_workbench_opens_from_navigation_and_shares_the_control_center_toggle() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = H::new();
    h.app.settings.page_order.swap(0, CONTROL_CENTER_PAGE);
    h.app.settings.save();
    h.app = App::new(&h.ctx, Options { fetch_lyrics: false, pet_idle: 1e9 });
    assert_eq!(h.app.page(), CONTROL_CENTER_PAGE);
    assert!(h.app.control_center_open);
    assert_eq!(h.app.controls.view, View::Workbench);

    h.app.show_page(SHELF_PAGE);
    h.hover(H::local(220.0, 60.0), 0.8);
    h.click(H::local(21.0, 68.0));
    assert_eq!(h.app.page(), CONTROL_CENTER_PAGE);
    assert_eq!(h.app.controls.view, View::Workbench);

    h.app.set_page_visible(CONTROL_CENTER_PAGE, false);
    assert!(!h.app.control_center_open);
    assert_eq!(h.app.page(), SHELF_PAGE);
    h.app.show_workbench();
    assert!(!h.app.control_center_open);
    assert!(!h.app.module_on(CONTROL_CENTER_PAGE));
    assert!(h.app.settings_open);
    assert_eq!(h.app.settings_tab, crate::extras::SETTINGS_TAB_CONTROL_CENTER);
    let settings = settings_frame(&mut h, egui::vec2(690.0, 720.0), vec![]);
    text_position(&settings, "工作台");
    h.app.show_control_center();
    assert!(!h.app.control_center_open);

    h.app.set_page_visible(CONTROL_CENTER_PAGE, true);
    h.app.show_control_center();
    assert!(h.app.control_center_open);
    assert_eq!(h.app.controls.view, View::Home);

    let size = egui::vec2(690.0, 720.0);
    for _ in 0..3 { settings_frame(&mut h, size, vec![]); }
    let open = text_position(&settings_frame(&mut h, size, vec![]), "打开");
    for pressed in [true, false] {
        settings_frame(&mut h, size, vec![
            egui::Event::PointerMoved(open),
            egui::Event::PointerButton { pos: open, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() },
        ]);
    }
    assert!(!h.app.settings_open);
    assert_eq!(h.app.controls.view, View::Workbench);
}

#[test]
fn appearance_defaults_and_custom_colors_persist_with_readable_text() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h=H::new();
    h.app=App::new(&h.ctx,Options{fetch_lyrics:false,pet_idle:1e9});
    assert_eq!(h.app.settings.skin,Skin::GlassDark);
    assert!(h.app.settings.glass_blur);
    assert_eq!(h.app.settings.glass_opacity,55);
    for color in [[225,235,248],[30,46,72],[255,200,80]] {
        h.app.settings.page_color=Some(color);
        h.app.settings.accent_color=Some([130,95,230]);
        h.app.settings.glass_opacity=60;
        h.app.settings.save();
        let loaded=Settings::load();
        assert_eq!(loaded.page_color,Some(color));
        assert_eq!(loaded.accent_color,Some([130,95,230]));
        assert_eq!(loaded.glass_opacity,60);
        let palette=h.app.skin_palette().unwrap();
        assert_eq!(palette.paper,color);
        assert_eq!(palette.accent,Some([130,95,230]));
        assert!(crate::glass::contrast(color.map(|c|c as f32/255.0),palette.ink.map(|c|c as f32/255.0))>4.5);
        let [r,g,b,a]=h.app.preview_fill().to_srgba_unmultiplied();
        for (actual,expected) in [r,g,b].into_iter().zip(color) {assert!(actual.abs_diff(expected)<=1);}
        assert!(a>100 && a<255);
    }
    for shade in 0..=255 {
        h.app.settings.page_color=Some([shade;3]);
        let palette=h.app.skin_palette().unwrap();
        assert!(crate::glass::contrast([shade as f32/255.0;3],palette.ink.map(|c|c as f32/255.0))>=4.5,"Unreadable custom gray: {shade}");
    }
    let file=crate::model::config_dir().join("settings.txt");
    std::fs::write(file,"page_color=#中文\naccent_color=#zz0000\nglass_opacity=255\n").unwrap();
    let invalid=Settings::load();
    assert_eq!(invalid.page_color,None);
    assert_eq!(invalid.accent_color,None);
    assert_eq!(invalid.glass_opacity,95);
}

#[test]
fn appearance_reset_restores_frosted_glass_and_keeps_page_order() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.app.settings.skin=Skin::Classic;
    h.app.settings.page_color=Some([80,70,100]);
    h.app.settings.accent_color=Some([210,90,100]);
    h.app.settings.glass_opacity=90;
    h.app.settings.glass_blur=false;
    h.app.settings.page_order.swap(0,11);
    let order=h.app.settings.page_order;
    h.app.interaction.set_mode(crate::island_interaction::OpenMode::Click,false);
    h.app.interaction.config.liquid_drag=false;
    h.app.interaction.config.press_feedback=false;
    h.app.interaction.save();
    h.app.interaction.pause();
    h.app.settings_tab=crate::extras::SETTINGS_TAB_APPEARANCE;
    h.app.open_settings();
    let size=egui::vec2(690.0,1000.0);
    for _ in 0..3 {settings_frame(&mut h,size,vec![]);}
    let output=settings_frame(&mut h,size,vec![]);
    let reset=text_position(&output,"恢复默认外观");
    for pressed in [true,false] {
        settings_frame(&mut h,size,vec![egui::Event::PointerMoved(reset),egui::Event::PointerButton{pos:reset,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()}]);
    }
    let saved=Settings::load();
    assert_eq!(saved.skin,Skin::GlassDark);
    assert!(saved.glass_blur);
    assert_eq!(saved.page_color,None);
    assert_eq!(saved.accent_color,None);
    assert_eq!(saved.glass_opacity,55);
    assert_eq!(saved.page_order,order);
    assert!(h.app.interaction.paused,"Reset Appearance must preserve an explicit pause");
    assert_eq!(h.app.interaction.config.mode,crate::island_interaction::OpenMode::Click);
    assert!(!h.app.interaction.config.liquid_drag && !h.app.interaction.config.press_feedback);
}

#[test]
#[ignore = "Export the actual settings and island screens for visual review"]
fn export_island_customization_preview() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    let dir=std::path::PathBuf::from(std::env::var("DAOZAI_PREVIEW_DIR").expect("Set DAOZAI_PREVIEW_DIR"));
    std::fs::create_dir_all(&dir).unwrap();
    h.app.settings.skin=Skin::GlassDark;
    h.app.open_settings();
    let mut raster=crate::preview_raster::Raster::new(690,1200);
    for (name,tab) in [("appearance",crate::extras::SETTINGS_TAB_APPEARANCE),("pages",crate::extras::SETTINGS_TAB_PAGES)] {
        h.app.settings_tab=tab;
        for _ in 0..4 {
            let output=settings_frame(&mut h,egui::vec2(690.0,1200.0),vec![]);
            raster.update_textures(&output.textures_delta);
            raster.buf.fill([0.14,0.16,0.22,1.0]);
            raster.draw(&h.ctx.tessellate(output.shapes,output.pixels_per_point),output.pixels_per_point);
        }
        let mut rgba=Vec::new();raster.to_rgba8(&mut rgba);
        image::save_buffer(dir.join(format!("{name}.png")),&rgba,690,1200,image::ColorType::Rgba8).unwrap();
    }
}
