use super::{ENV_LOCK, H};
use crate::app::{Cmd, Env, CONTROL_CENTER_PAGE, MUSIC_PAGE, SHELF_PAGE, WEATHER_PAGE, WIN_H, WIN_W};
use eframe::egui::{self, Event, Id, Key, Pos2, Rect, Vec2};

fn response(h: &H, id: impl std::hash::Hash) -> egui::Response {
    h.ctx.read_response(Id::new(("card", true, id))).expect("visible native page control")
}

fn key(key: Key) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }
}

fn draw(h: &mut H, events: Vec<Event>) {
    let size=if h.app.settings.dock.is_side() {
        Vec2::new(crate::side_dock::SIDE_W, crate::side_dock::SIDE_H)
    } else { Vec2::new(WIN_W, WIN_H) };
    h.t+=1.0/60.0;
    let env=Env {t:h.t, cursor:h.cursor, clock:"09:41:00".into(), today:"2026-10-28".into(),
        date:"10月28日 周三".into(), screen_locked:h.screen_locked,
        fullscreen_hidden:h.fullscreen, media:h.media.clone(), ..Default::default()};
    let win=Rect::from_min_size(Pos2::ZERO,size);
    let out=h.ctx.run(egui::RawInput { screen_rect:Some(win), time:Some(h.t), events, focused:true,
        hovered_files:h.hovered_files.clone(),dropped_files:std::mem::take(&mut h.dropped_files),..Default::default() }, |ctx| {
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
            let out=h.app.frame(ui,win,&env);
            h.hit=out.hit; h.region=out.region; h.file_drop_zone=out.file_drop_zone; h.cmds.extend(out.cmds);
        });
    });
    h.shapes=out.shapes;
}

fn settle(h: &mut H) {
    for _ in 0..70 {draw(h,vec![]);}
}

fn click(h: &mut H, id: impl std::hash::Hash) {
    let p=response(h,id).rect.center();
    assert!(h.hit.contains(p) && h.region.contains(p),"control must be inside the native window");
    h.cursor=Some(p);
    draw(h,vec![Event::PointerMoved(p)]);
    for pressed in [true,false] {
        draw(h,vec![Event::PointerButton {pos:p, button:egui::PointerButton::Primary, pressed, modifiers:Default::default()}]);
    }
}

fn open(h: &mut H) {
    settle(h);
    click(h,"page-switcher");
    assert!(h.app.page_switcher_open);
    draw(h,vec![]);
    // The footer moves as the existing island springs resize it. Keep the pointer inside.
    h.cursor=Some(response(h,"page-switcher-back").rect.center());
    settle(h);
}

#[test]
fn native_page_switcher_uses_enabled_order_and_original_workbench_route() {
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.app.settings.pet=false;
    h.app.settings.page_order=[8,11,3,0,1,2,4,5,6,7,9,10];
    h.app.settings.visible_pages.fill(false);
    for page in [WEATHER_PAGE,CONTROL_CENTER_PAGE,SHELF_PAGE,MUSIC_PAGE] {h.app.settings.visible_pages[page]=true;}
    h.app.show_page(WEATHER_PAGE);
    let order=h.app.settings.page_order;
    let visibility=h.app.settings.visible_pages;
    open(&mut h);
    let positions=[WEATHER_PAGE,CONTROL_CENTER_PAGE,SHELF_PAGE,MUSIC_PAGE]
        .map(|page|response(&h,("page-switcher-page",page)).rect.center());
    assert!(positions[0].x<positions[1].x && positions[1].x<positions[2].x && positions[3].y>positions[0].y);
    assert!(h.ctx.read_response(Id::new(("card",true,("page-switcher-page",crate::app::MAIL_PAGE)))).is_none());
    assert_eq!(h.app.page(),WEATHER_PAGE,"opening does not navigate");
    super::image_task_ui_tests::optional_preview(&h,"native-page-switcher-chinese",None);
    assert!(h.cmds.contains(&Cmd::Focus),"native picker must receive Escape");
    click(&mut h,("page-switcher-page",CONTROL_CENTER_PAGE));
    assert_eq!(h.app.page(),CONTROL_CENTER_PAGE);
    assert_eq!(h.app.controls.view,crate::system_controls::View::Workbench);
    assert!(!h.app.page_switcher_open);
    assert_eq!(h.app.settings.page_order,order);
    assert_eq!(h.app.settings.visible_pages,visibility);
}

#[test]
fn native_page_switcher_cancel_keeps_current_page_and_blocks_underlying_navigation() {
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();h.app.settings.pet=false;h.app.show_page(MUSIC_PAGE);
    open(&mut h);
    draw(&mut h,vec![key(Key::ArrowRight)]);
    draw(&mut h,vec![Event::MouseWheel {unit:egui::MouseWheelUnit::Point,delta:Vec2::new(0.0,-120.0),modifiers:Default::default()}]);
    assert_eq!(h.app.page(),MUSIC_PAGE);
    assert!(h.app.page_switcher_open);
    click(&mut h,"page-switcher-back");
    assert_eq!(h.app.page(),MUSIC_PAGE);
    assert!(!h.app.page_switcher_open);
    open(&mut h);
    draw(&mut h,vec![key(Key::Escape)]);
    assert!(h.app.open && !h.app.page_switcher_open,"Escape returns to the page without collapsing it");
    assert_eq!(h.app.page(),MUSIC_PAGE);
    settle(&mut h);
    let p=response(&h,"nav-r").rect.center();h.cursor=Some(p);
    draw(&mut h,vec![key(Key::ArrowLeft),Event::Key {key:Key::ArrowLeft,physical_key:None,pressed:false,repeat:false,modifiers:Default::default()}]);
    assert_ne!(h.app.page(),MUSIC_PAGE,"normal keyboard navigation resumes after cancel");
}

#[test]
fn native_page_switcher_does_not_click_music_controls_behind_tiles() {
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();h.app.settings.pet=false;
    h.media=crate::smtc::NowPlaying {source:"test-player.exe".into(), title:"Song".into(),playing:true,..Default::default()};
    h.app.show_page(MUSIC_PAGE);settle(&mut h);
    let play=response(&h,"m-play").rect.center();
    open(&mut h);h.cmds.clear();h.cursor=Some(play);
    draw(&mut h,vec![Event::PointerMoved(play)]);
    for pressed in [true,false] {draw(&mut h,vec![Event::PointerButton {pos:play,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()}]);}
    assert!(!h.cmds.iter().any(|cmd|matches!(cmd,Cmd::Media(_))),"the covered page must not register live controls");
}

#[test]
fn native_page_switcher_suspends_and_restores_real_inline_task_drafts() {
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    for mode in ["add","edit","empty"] {
        for escape in [false,true] {
            let mut h=H::new();h.app.settings.pet=false;
            h.app.todos.items=vec![crate::model::TodoItem::new("Existing task")];h.app.todos.save();
            h.app.show_page(crate::app::TODO_PAGE);settle(&mut h);
            click(&mut h,if mode=="edit" {"t-edit"}else{"t-add"});
            if mode!="empty" {draw(&mut h,vec![Event::Text(" draft".into())]);}
            let draft=h.app.buf.clone();let editing=h.app.editing;let adding=h.app.adding;
            assert_eq!(mode=="empty",draft.is_empty());
            open(&mut h);
            assert_eq!(h.app.buf,draft);assert_eq!(h.app.editing,editing);assert_eq!(h.app.adding,adding);
            // A native focus transition must not discard an empty draft hidden by the picker.
            h.app.foreground_changed(&h.ctx);
            draw(&mut h,vec![key(Key::ArrowLeft),Event::Text("changed behind picker".into()),key(Key::Enter)]);
            assert_eq!(h.app.buf,draft);assert_eq!(h.app.editing,editing);assert_eq!(h.app.adding,adding);
            assert_eq!(h.app.todos.items.len(),1);assert_eq!(h.app.todos.items[0].text,"Existing task");
            assert_eq!(crate::model::TodoList::load().items[0].text,"Existing task");
            assert!(h.ctx.read_response(Id::new("todo-input")).is_none(),"hidden TextEdit must not be registered");
            if escape {draw(&mut h,vec![key(Key::Escape)]);} else {click(&mut h,"page-switcher-back");}
            draw(&mut h,vec![]);
            assert!(!h.app.page_switcher_open);assert_eq!(h.app.buf,draft);
            assert_eq!(h.app.editing,editing);assert_eq!(h.app.adding,adding);
            assert!(h.ctx.read_response(Id::new("todo-input")).is_some(),"return restores the actual editor");
            draw(&mut h,vec![Event::Text(" resumed".into())]);
            assert!(h.app.buf.ends_with(" resumed"),"restored editor must regain keyboard focus");
        }
    }
}

#[test]
fn native_page_switcher_suspends_all_drop_targets_then_restores_image_import() {
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();h.app.settings.pet=false;h.app.show_image_tools();
    let path=crate::model::config_dir().join("picker-drop.png");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    image::RgbaImage::from_pixel(8,4,image::Rgba([80,120,180,255])).save(&path).unwrap();
    open(&mut h);
    assert!(h.file_drop_zone.is_none(),"picker exposes no native image, plugin, or shelf drop target");
    h.hovered_files=vec![egui::HoveredFile {path:Some(path.clone()),..Default::default()}];
    draw(&mut h,vec![]);
    assert!(h.app.page_switcher_open && !h.app.drag_hot);
    h.dropped_files.push(egui::DroppedFile {path:Some(path.clone()),..Default::default()});
    draw(&mut h,vec![]);
    assert!(h.app.page_switcher_open);assert_eq!(h.app.controls.view,crate::system_controls::View::Images);
    assert!(h.app.image_tools.source.is_none() && h.app.shelf.items.is_empty(),"covered drop must not import or fall back to Shelf");
    assert!(h.file_drop_zone.is_none());h.hovered_files.clear();
    click(&mut h,"page-switcher-back");draw(&mut h,vec![]);
    assert!(h.file_drop_zone.is_some(),"normal image drop target resumes after returning");
    h.dropped_files.push(egui::DroppedFile {path:Some(path.clone()),..Default::default()});draw(&mut h,vec![]);
    let deadline=std::time::Instant::now()+std::time::Duration::from_secs(5);
    while h.app.image_tools.source.is_none() {
        assert!(std::time::Instant::now()<deadline,"timed out waiting for real image decoding: {:?}",h.app.image_tools.message);
        std::thread::sleep(std::time::Duration::from_millis(5));
        draw(&mut h,vec![]);
    }
    let source=h.app.image_tools.source.as_ref().unwrap();
    assert_eq!(source.source_path,path);assert_eq!((source.width,source.height),(8,4));
    assert!(h.app.shelf.items.is_empty());
    assert_eq!(h.app.controls.view,crate::system_controls::View::Images);
}

#[test]
fn native_page_switcher_pagination_reaches_every_enabled_page() {
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();h.app.settings.pet=false;h.app.settings.visible_pages.fill(true);
    h.app.show_page(MUSIC_PAGE);open(&mut h);
    assert!(h.ctx.read_response(Id::new(("card",true,("page-switcher-page",CONTROL_CENTER_PAGE)))).is_none());
    click(&mut h,"page-switcher-next");draw(&mut h,vec![]);
    assert!(response(&h,("page-switcher-page",CONTROL_CENTER_PAGE)).rect.is_positive());
    click(&mut h,"page-switcher-previous");draw(&mut h,vec![]);
    assert!(response(&h,("page-switcher-page",MUSIC_PAGE)).rect.is_positive());
    click(&mut h,"page-switcher-next");draw(&mut h,vec![]);
    click(&mut h,("page-switcher-page",CONTROL_CENTER_PAGE));
    assert_eq!(h.app.page(),CONTROL_CENTER_PAGE);
}

#[test]
fn native_page_switcher_ime_escape_and_visibility_lifecycle() {
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();h.app.settings.pet=false;h.app.show_page(MUSIC_PAGE);open(&mut h);
    draw(&mut h,vec![Event::Ime(egui::ImeEvent::Enabled),key(Key::Escape)]);
    assert!(h.app.page_switcher_open,"IME owns Escape while composing");
    draw(&mut h,vec![Event::Ime(egui::ImeEvent::Disabled)]);
    draw(&mut h,vec![key(Key::Escape)]);
    assert!(!h.app.page_switcher_open);
    for hidden in 0..3 {
        h.app.show_page(MUSIC_PAGE);h.screen_locked=false;h.fullscreen=false;open(&mut h);
        if hidden==0 {h.screen_locked=true;} else if hidden==1 {h.fullscreen=true;} else {h.app.collapse_for_capture();}
        draw(&mut h,vec![]);
        assert!(!h.app.page_switcher_open,"picker must not survive a hidden or collapsed island");
    }
}

#[test]
fn native_page_switcher_fits_all_docks_languages_and_animation_preferences() {
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    for language in [crate::locale::Language::Chinese,crate::locale::Language::English] {
        for dock in crate::model::Dock::ALL {
            for animation_time in [0.0,0.15] {
                let mut h=H::new();h.app.settings.pet=false;h.app.settings.dock=dock;
                h.app.settings.language=language;crate::locale::set(language);
                h.ctx.style_mut(|style|style.animation_time=animation_time);
                h.app.settings.visible_pages.fill(true);h.app.show_page(MUSIC_PAGE);open(&mut h);
                if dock==crate::model::Dock::Top && animation_time>0.0 && language==crate::locale::Language::English {
                    super::image_task_ui_tests::optional_preview(&h,"native-page-switcher-english",None);
                }
                for page in [MUSIC_PAGE,SHELF_PAGE,WEATHER_PAGE] {
                    let rect=response(&h,("page-switcher-page",page)).interact_rect;
                    assert!(h.hit.contains_rect(rect) && h.region.contains_rect(rect),"{language:?}/{dock:?}: native region clips a tile");
                    for shape in &h.shapes {
                        if let egui::Shape::Text(text)=&shape.shape {
                            let bounds=text.visual_bounding_rect();
                            if shape.clip_rect.intersects(rect) && rect.contains(bounds.center()) {
                                assert!(rect.expand(0.5).contains_rect(bounds),"tile label overflow: {}",text.galley.text());
                            }
                        }
                    }
                }
                click(&mut h,("page-switcher-page",SHELF_PAGE));
                assert_eq!(h.app.page(),SHELF_PAGE);
            }
        }
    }
    crate::locale::set(crate::locale::Language::Chinese);
}

#[cfg(feature="sdk-js")]
#[test]
fn native_page_switcher_keeps_plugin_shortcut_gate_and_ordered_status_pages() {
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();h.app.settings.pet=false;
    let folder=crate::model::config_dir().join("page-switcher-status");std::fs::create_dir_all(&folder).unwrap();
    let manifest=folder.join("plugin.json");
    std::fs::write(&manifest,serde_json::json!({"id":"test.page-switcher-status","name":"Very long English status page label that must fit","author":"Test","version":"1.0.0","api":1,
        "runtime":"js","entry":"main.js","cover":"cover.png","owner":"status","capabilities":["status.page"],"dataVersion":1,"permissions":{},"settings":[]}).to_string()).unwrap();
    std::fs::write(folder.join("main.js"),"function refresh() {return {status:{state:'idle',label:'Ready'}};}").unwrap();
    std::fs::write(folder.join("cover.png"),include_bytes!("../spike/examples/payday/cover.png")).unwrap();
    h.app.plugins.install(&manifest).unwrap();h.app.plugins.enable("test.page-switcher-status",true).unwrap();
    h.app.settings.plugin_page_order=vec![("test.page-switcher-status".into(),0)];
    h.app.settings.visible_pages.fill(false);h.app.settings.visible_pages[MUSIC_PAGE]=true;
    h.app.settings.show_page_shortcuts=true;h.app.show_page(MUSIC_PAGE);open(&mut h);
    let plugin=crate::app::PAGE_NAMES.len();
    let tile=response(&h,("page-switcher-page",plugin)).rect;
    assert!(tile.left()<response(&h,("page-switcher-page",MUSIC_PAGE)).rect.left());
    let label=h.shapes.iter().find_map(|shape|match &shape.shape {egui::Shape::Text(text) if text.galley.text().starts_with("Very long")=>Some(text.visual_bounding_rect()),_=>None}).unwrap();
    assert!(tile.contains_rect(label),"long plugin names are fitted within their tile");
    click(&mut h,("page-switcher-page",plugin));assert_eq!(h.app.page(),plugin);
    assert_eq!(h.app.expanded_height(),crate::plugin_status_ui::STATUS_PAGE_H,"native switcher does not enable the shortcuts plugin");
    super::install_page_shortcuts_fixture(&mut h);h.app.plugins.enable(super::SHORTCUT_FIXTURE_ID,true).unwrap();
    draw(&mut h,vec![]);assert!(h.app.expanded_height()>crate::plugin_status_ui::STATUS_PAGE_H);
    let preference=h.app.settings.show_page_shortcuts;
    open(&mut h);click(&mut h,"page-switcher-back");
    assert_eq!(h.app.settings.show_page_shortcuts,preference);
}
