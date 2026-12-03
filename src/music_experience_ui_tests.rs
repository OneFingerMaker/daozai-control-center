//! Music appearance checks use local media/lyrics fixtures and the real App frame.
use super::{ENV_LOCK, H};
use crate::{
    app::{Cmd, CANVAS_W, MUSIC_PAGE, WIN_H, WIN_W},
    model::{Dock, Settings, Skin},
    smtc::{MediaKind, NowPlaying, Transport},
};
use eframe::egui::{self, Color32, Id, Pos2, Rect, Vec2};
use std::sync::Arc;

fn quiet_harness() -> H {
    let mut h = H::new(); // fetch_lyrics=false; no player, network, or lyric worker.
    h.app.settings.pet = false;
    h.app.settings.notifications = false;
    if h.app.market.automatic() {
        h.app.market.toggle_automatic();
    }
    h
}

fn cover(color: Color32) -> Arc<egui::ColorImage> {
    Arc::new(egui::ColorImage::new([48, 48], color))
}

fn song(artwork: Option<Arc<egui::ColorImage>>) -> NowPlaying {
    NowPlaying {
        source: "cloudmusic.exe".into(),
        title: "雾中的来信".into(),
        artist: "示例歌手".into(),
        album: "本地界面夹具".into(),
        position: 45.0,
        duration: 180.0,
        playing: true,
        playback_type: MediaKind::Music,
        volume: Some((62, false)),
        artwork,
        ..Default::default()
    }
}

fn settle(h: &mut H, frames: usize) {
    for _ in 0..frames {
        super::frame_control_draw(h, None, vec![]);
    }
}

fn control(h: &H, id: &str) -> egui::Response {
    h.ctx
        .read_response(Id::new(("card", true, id)))
        .unwrap_or_else(|| panic!("expected actual music control {id}"))
}

fn click_control(h: &mut H, id: &str) {
    let point = control(h, id).interact_rect.center();
    super::frame_control_draw(h, Some(point), vec![egui::Event::PointerMoved(point)]);
    for pressed in [true, false] {
        super::frame_control_draw(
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

fn has_text(h: &H, expected: &str) -> bool {
    h.shapes.iter().any(|shape| {
        matches!(&shape.shape, egui::Shape::Text(text)
            if text.galley.text() == expected
                && text.opacity_factor > 0.9
                && shape.clip_rect.intersects(text.visual_bounding_rect()))
    })
}

#[test]
fn music_cover_preference_round_trips_and_legacy_config_keeps_manual_colors() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let _h = quiet_harness();
    let dir = crate::model::config_dir();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("settings.txt"),
        "accent_color=#DAA368\npage_color=#263441\nlyrics_enabled=0\n",
    )
    .unwrap();
    let mut settings = Settings::load();
    assert!(!Settings::default().music_cover_tint);
    assert!(
        !settings.music_cover_tint,
        "old settings must retain neutral music cards"
    );
    let colors = (settings.accent_color, settings.page_color);
    assert_eq!(colors, (Some([0xDA, 0xA3, 0x68]), Some([0x26, 0x34, 0x41])));
    settings.music_cover_tint = true;
    settings.save();
    let mut saved = Settings::load();
    assert!(saved.music_cover_tint);
    assert_eq!((saved.accent_color, saved.page_color), colors);
    assert!(!saved.lyrics_enabled, "appearance must not enable lyrics");
    saved.music_cover_tint = false;
    saved.save();
    let disabled = Settings::load();
    assert!(!disabled.music_cover_tint);
    assert_eq!((disabled.accent_color, disabled.page_color), colors);
}

#[test]
fn music_late_cover_and_replacement_refresh_tint_but_progress_reuses_texture() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = quiet_harness();
    h.app.settings.music_cover_tint = true;
    h.ctx.style_mut(|style| style.animation_time = 0.0);
    h.media = song(None);
    h.app.show_page(MUSIC_PAGE);
    h.frame(vec![]);
    assert!(h.app.music_artwork.is_none());
    assert_eq!(h.app.music_appearance.tint(), None);

    let late = cover(Color32::from_rgb(214, 70, 44));
    h.media.artwork = Some(late.clone());
    h.frame(vec![]);
    let first = h
        .app
        .music_appearance
        .tint()
        .expect("same song may receive its real cover later");
    assert!(first.r() > first.b());
    assert!(
        !h.app.music_appearance.animating(),
        "disabled UI animation applies the current cover immediately"
    );
    let (cached, texture) = h.app.music_artwork.as_ref().unwrap();
    assert!(Arc::ptr_eq(cached, &late));
    let original_id = texture.id();
    for position in 46..76 {
        h.media.position = f64::from(position);
        h.frame(vec![]);
        assert_eq!(h.app.music_artwork.as_ref().unwrap().1.id(), original_id);
        assert_eq!(h.app.music_appearance.tint(), Some(first));
    }

    h.ctx.style_mut(|style| style.animation_time = 0.15);
    let next = cover(Color32::from_rgb(36, 104, 218));
    h.media.title = "另一首本地歌曲".into();
    h.media.artwork = Some(next.clone());
    h.frame(vec![]);
    assert_ne!(h.app.music_artwork.as_ref().unwrap().1.id(), original_id);
    assert!(Arc::ptr_eq(&h.app.music_artwork.as_ref().unwrap().0, &next));
    if crate::bar_layout::animations_enabled() {
        assert!(
            h.app.music_appearance.animating(),
            "a real cover change should fade instead of jumping"
        );
    }
    for _ in 0..40 {
        h.frame(vec![]);
    }
    let settled = h.app.music_appearance.tint().unwrap();
    assert!(settled.b() > settled.r());
    assert!(!h.app.music_appearance.animating());
    assert!(
        h.app.ly.rx.is_none(),
        "local appearance must not start a lyric fetch"
    );
}

#[test]
fn music_cover_ambience_clears_on_disable_missing_artwork_source_video_and_module_off() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    for transition in [
        "preference",
        "artwork",
        "source",
        "video",
        "module",
        "closed-player",
    ] {
        let mut h = quiet_harness();
        h.app.settings.music_cover_tint = true;
        h.app.settings.accent_color = Some([216, 154, 92]);
        h.ctx.style_mut(|style| style.animation_time = 0.0);
        h.media = song(Some(cover(Color32::from_rgb(28, 138, 202))));
        h.frame(vec![]);
        assert!(h.app.music_appearance.tint().is_some());
        match transition {
            "preference" => h.app.settings.music_cover_tint = false,
            "artwork" => h.media.artwork = None,
            "source" => {
                h.media.source = "QQMusic.exe".into();
                h.media.artwork = None;
            }
            "video" => h.media.playback_type = MediaKind::Video,
            "module" => h.app.set_page_visible(MUSIC_PAGE, false),
            "closed-player" => h.media = NowPlaying::default(),
            _ => unreachable!(),
        }
        h.frame(vec![]);
        assert_eq!(
            h.app.music_appearance.tint(),
            None,
            "old cover survived {transition}"
        );
        assert!(
            !h.app.music_appearance.animating(),
            "a cleared tint must not keep repainting: {transition}"
        );
        assert_eq!(h.app.settings.accent_color, Some([216, 154, 92]));
        if transition != "preference" {
            assert!(
                h.app.music_artwork.is_none(),
                "old texture survived {transition}"
            );
        }
    }
}

#[test]
fn music_cards_keep_lyrics_transport_and_session_volume_usable_on_every_dock_and_skin() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    for skin in [Skin::Classic, Skin::Cream] {
        for dock in Dock::ALL {
            for enabled in [false, true] {
                let mut h = quiet_harness();
                h.app.settings.skin = skin;
                h.app.settings.dock = dock;
                h.app.settings.music_cover_tint = enabled;
                h.app.settings.accent_color = Some([186, 118, 76]);
                h.app.show_lyrics = true;
                h.media = song(Some(cover(Color32::from_rgb(36, 118, 196))));
                h.volume = Some((34, false));
                h.app.volume_ui = h.volume;
                h.app.show_page(MUSIC_PAGE);
                settle(&mut h, 1);
                h.app.set_lyrics(
                    "雾中的来信",
                    "示例歌手",
                    180.0,
                    crate::lyrics::parse_lrc("[00:00]上一句\n[00:30]当前歌词\n[01:00]下一句"),
                );
                settle(&mut h, 110);
                assert!(has_text(&h, "当前歌词"), "{skin:?} {dock:?} tint={enabled}");
                for id in ["m-lyr", "m-prev", "m-play", "m-next", "m-volume"] {
                    let response = control(&h, id);
                    assert!(
                        response.interact_rect.width() > 18.0
                            && response.interact_rect.height() > 18.0
                    );
                    assert!(
                        h.hit.expand(0.5).contains_rect(response.interact_rect),
                        "{dock:?} {id} escaped native hit area"
                    );
                }
                if dock == Dock::Top {
                    let name = format!(
                        "music-{}-{}",
                        if skin == Skin::Cream { "cream" } else { "dark" },
                        if enabled { "tint-on" } else { "tint-off" }
                    );
                    optional_preview(&h, &name);
                }
                h.cmds.clear();
                click_control(&mut h, "m-play");
                assert!(h.cmds.contains(&Cmd::Media(Transport::Toggle)));
                click_control(&mut h, "m-lyr");
                assert!(!h.app.show_lyrics);
                settle(&mut h, 3);
                assert!(!has_text(&h, "当前歌词"));
                click_control(&mut h, "m-volume");
                assert!(h.app.music_volume_open);
                click_control(&mut h, "m-volume-mute");
                assert!(h.cmds.contains(&Cmd::MusicVolume(
                    Transport::SetMute(true),
                    "cloudmusic.exe".into()
                )));
                assert_eq!(
                    h.app.volume_ui,
                    Some((34, false)),
                    "music controls must leave system volume alone"
                );
                assert_eq!(h.app.settings.accent_color, Some([186, 118, 76]));
                assert_eq!(h.app.page(), MUSIC_PAGE);
                assert!(h.app.ly.rx.is_none());
            }
        }
    }
}

#[test]
fn music_cover_color_does_not_change_workbench_cards_or_manual_accent() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = quiet_harness();
    h.app.settings.music_cover_tint = true;
    h.app.settings.accent_color = Some([210, 154, 96]);
    h.ctx.style_mut(|style| style.animation_time = 0.0);
    h.media = song(Some(cover(Color32::from_rgb(28, 138, 202))));
    h.app.show_workbench();
    settle(&mut h, 110);
    assert!(
        h.app.music_appearance.tint().is_some(),
        "fixture must keep an active colored cover"
    );
    let fills = |h: &H| {
        h.shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect)
                    if rect.rect.width() > 50.0
                        && rect.rect.height() > 20.0
                        && rect.fill.a() > 0 =>
                {
                    Some(rect.fill)
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let with_tint = fills(&h);
    assert!(
        !with_tint.is_empty(),
        "actual workbench card surfaces must be drawn"
    );
    h.app.settings.music_cover_tint = false;
    settle(&mut h, 10);
    assert_eq!(
        fills(&h),
        with_tint,
        "music ambience must not recolor another page"
    );
    assert_eq!(h.app.settings.accent_color, Some([210, 154, 96]));
}

#[test]
fn music_paused_cover_finishes_its_fade_and_reduced_motion_returns_to_idle_refresh() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = quiet_harness();
    h.app.settings.music_cover_tint = true;
    h.app.settings.show_performance = false;
    h.app.show_lyrics = false;
    h.media = song(Some(cover(Color32::from_rgb(212, 72, 42))));
    h.media.playing = false;
    h.app.show_page(MUSIC_PAGE);
    for _ in 0..90 {
        h.frame(vec![]);
    }
    assert!(!h.app.music_appearance.animating());
    assert!(h.repaint_after > std::time::Duration::from_millis(100));

    h.media.artwork = Some(cover(Color32::from_rgb(30, 104, 218)));
    h.frame(vec![]);
    if crate::bar_layout::animations_enabled() && h.ctx.style().animation_time > 0.0 {
        assert!(h.app.music_appearance.animating());
        assert!(
            h.repaint_after <= std::time::Duration::from_millis(34),
            "a paused track still needs frames while its new cover color fades"
        );
    }
    for _ in 0..40 {
        h.frame(vec![]);
    }
    assert!(!h.app.music_appearance.animating());
    assert!(
        h.repaint_after > std::time::Duration::from_millis(100),
        "settled cover ambience must not keep a paused player at animation rate"
    );

    h.ctx.style_mut(|style| style.animation_time = 0.0);
    h.media.artwork = Some(cover(Color32::from_rgb(224, 168, 42)));
    h.frame(vec![]);
    let tint = h.app.music_appearance.tint().unwrap();
    assert!(tint.r() > tint.b());
    assert!(!h.app.music_appearance.animating());
    assert!(
        h.repaint_after > std::time::Duration::from_millis(100),
        "reduced motion must apply the new color without a fade timer"
    );
}

/// Optional real App raster preview. Include the actual artwork texture as well
/// as the font atlas; otherwise software previews incorrectly show a white cover.
#[test]
#[ignore = "optional local interface captures with synthetic cover artwork"]
fn export_music_experience_previews() {
    if std::env::var_os("DAOZAI_MUSIC_EXPERIENCE_PREVIEW_DIR").is_none() { return; }
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    for (name, skin, lyrics, empty, english, warm) in [
        ("music-dark", Skin::GlassDark, true, false, false, false),
        ("music-light", Skin::GlassLight, true, false, false, true),
        ("music-compact", Skin::GlassDark, false, false, false, false),
        ("music-empty", Skin::GlassDark, false, true, false, false),
        ("music-en", Skin::Cream, true, false, true, true),
    ] {
        let mut h = quiet_harness();
        h.app.settings.skin = skin;
        h.app.settings.music_cover_tint = true;
        h.app.show_lyrics = lyrics;
        h.ctx.style_mut(|style| style.animation_time = 0.0);
        if !empty {
            // Original synthetic landscape, not a third-party album resource.
            let mut artwork = egui::ColorImage::new([128, 128], Color32::BLACK);
            for y in 0..128 {
                for x in 0..128 {
                    let t = y as f32 / 127.0;
                    let sky = if warm {(Color32::from_rgb(183,70,61),Color32::from_rgb(241,180,112))}
                        else {(Color32::from_rgb(23,57,91),Color32::from_rgb(77,151,164))};
                    let mut color = crate::paint::mix(sky.0, sky.1, t);
                    if (x as i32-87).pow(2)+(y as i32-40).pow(2)<19*19 {color=Color32::from_rgb(248,222,166);}
                    if y as f32 > 83.0 + (x as f32 / 24.0).sin()*10.0 {color=Color32::from_rgb(24,57,70);}
                    if y as f32 > 108.0 + (x as f32 / 32.0+1.5).sin()*8.0 {color=Color32::from_rgb(15,35,49);}
                    artwork.pixels[y*128+x]=color;
                }
            }
            h.media = song(Some(Arc::new(artwork)));
            if english {h.media.title="Letters through the mist".into();h.media.artist="Demo artist".into();}
        }
        h.app.show_page(MUSIC_PAGE);
        settle(&mut h, 1);
        if !empty {
            let text = if english {"[00:00]A quiet evening\n[00:30]Across the water\n[01:00]We find our way"}
                else {"[00:00]把晚风写进信里\n[00:30]越过山海抵达你\n[01:00]等一片晴朗的天"};
            h.app.set_lyrics(&h.media.title,&h.media.artist,h.media.duration,crate::lyrics::parse_lrc(text));
        }
        crate::locale::set(if english {crate::locale::Language::English}else{crate::locale::Language::Chinese});
        settle(&mut h, 110);
        optional_preview(&h,name);
    }
    crate::locale::set(crate::locale::Language::Chinese);
}

fn optional_preview(h: &H, name: &str) {
    let Some(directory) = std::env::var_os("DAOZAI_MUSIC_EXPERIENCE_PREVIEW_DIR") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    std::fs::create_dir_all(&directory).unwrap();
    let size = if h.app.settings.dock.is_side() {
        Vec2::new(crate::side_dock::SIDE_W, crate::side_dock::SIDE_H)
    } else {
        Vec2::new(WIN_W, WIN_H)
    };
    let canvas = Vec2::new(CANVAS_W.max(size.x), size.y);
    let ppp = h.ctx.pixels_per_point();
    let mut raster = crate::preview_raster::Raster::new(
        (canvas.x * ppp).round() as usize,
        (canvas.y * ppp).round() as usize,
    );
    let mut textures = egui::TexturesDelta::default();
    textures.set.push((
        egui::TextureId::default(),
        egui::epaint::ImageDelta::full(
            h.ctx.fonts(|fonts| fonts.image()),
            egui::TextureOptions::LINEAR,
        ),
    ));
    if let Some((image, texture)) = &h.app.music_artwork {
        textures.set.push((
            texture.id(),
            egui::epaint::ImageDelta::full(image.clone(), egui::TextureOptions::LINEAR),
        ));
    }
    raster.update_textures(&textures);
    raster.buf.fill([0.16, 0.19, 0.24, 1.0]);
    raster.draw(&h.ctx.tessellate(h.shapes.clone(), ppp), ppp);
    let mut pixels = Vec::new();
    raster.to_rgba8(&mut pixels);
    let image = image::RgbaImage::from_raw(raster.w as u32, raster.h as u32, pixels).unwrap();
    let bounds = h
        .hit
        .expand(8.0)
        .intersect(Rect::from_min_size(Pos2::ZERO, canvas));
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
