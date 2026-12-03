//! The native surface consumes App snapshots; these tests need no Windows taskbar.
use super::{ENV_LOCK, H};
use crate::{
    app::{Cmd, Env, MUSIC_PAGE, WEATHER_PAGE},
    display_layout::{Bounds, Display},
    model::{Dock, Settings, Skin},
    smtc::{MediaKind, NowPlaying, Transport},
    taskbar_geometry::PixelRect,
    taskbar_music::{Action, Snapshot},
};

const SOURCE: &str = "cloudmusic.exe";
const TITLE: &str = "任务栏本地测试歌曲";
const ARTIST: &str = "示例歌手";

fn display(id: &str, left: i32, primary: bool) -> Display {
    Display {
        id: id.into(),
        label: format!("测试显示器 {id}"),
        bounds: Bounds {
            left,
            top: 0,
            right: left + 1920,
            bottom: 1080,
        },
        work: Bounds {
            left,
            top: 0,
            right: left + 1920,
            bottom: 1032,
        },
        auto_bottom: 0,
        primary,
        dpi: 120,
    }
}

fn fixture() -> H {
    let mut h = H::new(); // H disables all lyric fetching.
    h.app.settings.pet = false;
    h.app.settings.notifications = false;
    h.app.settings.taskbar_music = true;
    h.app.settings.taskbar_lyrics = true;
    h.app.settings.lyrics_enabled = false;
    h.app.settings.island_lyrics = false;
    h.app.show_lyrics = false;
    h.app.taskbar_visible = true;
    h.app.displays = vec![display("primary", 0, true), display("left", -1920, false)];
    h.app.settings.display_id = "left".into();
    if h.app.market.automatic() {
        h.app.market.toggle_automatic();
    }
    h.media = NowPlaying {
        source: SOURCE.into(),
        title: TITLE.into(),
        artist: ARTIST.into(),
        duration: 120.0,
        position: 9.8,
        playing: true,
        playback_type: MediaKind::Music,
        volume: Some((61, false)),
        ..Default::default()
    };
    h.app.collapse_for_capture();
    h.frame(vec![]);
    set_lyrics(&mut h, "[00:00]开头\n[00:10]中段\n[00:20]尾段");
    h
}

fn set_lyrics(h: &mut H, lrc: &str) {
    h.app
        .set_lyrics(TITLE, ARTIST, 120.0, crate::lyrics::parse_lrc(lrc));
}

fn hidden_media(snapshot: &Snapshot) {
    assert!(!snapshot.visible);
    assert!(snapshot.monitor.is_none());
    assert!(snapshot.source.is_empty() && snapshot.title.is_empty() && snapshot.artist.is_empty());
    assert!(snapshot.lyric.is_none());
    assert!(!snapshot.playing);
    assert!(snapshot.accent.is_none());
}

#[test]
fn taskbar_preferences_default_off_and_round_trip_without_moving_the_island() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let _h = fixture();
    let directory = crate::model::config_dir();
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("settings.txt"),
        "dock=left\nisland_offset=-75\ndisplay_id=left\nisland_lyrics=0\n",
    )
    .unwrap();
    let mut legacy = Settings::load();
    assert!(!Settings::default().taskbar_music && Settings::default().taskbar_lyrics);
    assert!(!legacy.taskbar_music && legacy.taskbar_lyrics);
    let placement = (legacy.dock, legacy.island_offset, legacy.display_id.clone());
    assert_eq!(placement, (Dock::Left, -75, "left".to_owned()));
    legacy.taskbar_music = true;
    legacy.taskbar_lyrics = false;
    legacy.save();
    let mut saved = Settings::load();
    assert!(saved.taskbar_music && !saved.taskbar_lyrics);
    assert_eq!(
        (saved.dock, saved.island_offset, saved.display_id.clone()),
        placement
    );
    assert!(
        !saved.island_lyrics,
        "taskbar mode must not enable collapsed island lyrics"
    );
    saved.taskbar_music = false;
    saved.taskbar_lyrics = true;
    saved.save();
    let disabled = Settings::load();
    assert!(!disabled.taskbar_music && disabled.taskbar_lyrics);
    assert_eq!(
        (disabled.dock, disabled.island_offset, disabled.display_id),
        placement
    );
}

#[test]
fn taskbar_lyrics_work_on_side_docks_with_saved_delay_and_summary_fallback() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    for dock in [Dock::Left, Dock::Right] {
        let mut h = fixture();
        h.app.settings.dock = dock;
        h.app.settings.island_lyrics = false;
        h.app.settings.lyric_delay_ms = -350;
        h.frame(vec![]);
        let env = Env::default();
        let snapshot = h.app.taskbar_snapshot(&env);
        assert!(snapshot.visible);
        assert_eq!(snapshot.lyric.as_deref(), Some("中段"));
        assert_eq!(crate::taskbar_music::text(&snapshot).0, "中段");
        assert!(
            h.app.island_lyric().is_none(),
            "the side island's lyric restriction stays intact"
        );
        assert!(!h.app.settings.island_lyrics && !h.app.show_lyrics);

        h.app.settings.lyric_delay_ms = 500;
        h.frame(vec![]);
        assert_eq!(h.app.taskbar_snapshot(&env).lyric.as_deref(), Some("开头"));
        set_lyrics(&mut h, "没有时间戳的本地歌词");
        h.frame(vec![]);
        let unsynced = h.app.taskbar_snapshot(&env);
        assert!(unsynced.lyric.is_none());
        assert_eq!(crate::taskbar_music::text(&unsynced).0, TITLE);

        set_lyrics(&mut h, "[00:00]开头\n[00:10]中段\n[00:20]尾段");
        h.media.playing = false;
        h.frame(vec![]);
        let paused = h.app.taskbar_snapshot(&env);
        assert!(paused.visible && !paused.playing && paused.lyric.is_none());
        assert_eq!(crate::taskbar_music::text(&paused).0, TITLE);
        assert!(crate::taskbar_music::text(&paused).1.contains(ARTIST));
        assert!(
            h.app.ly.rx.is_none(),
            "fixture lyrics must not start a network request"
        );
    }
}

#[test]
fn taskbar_hidden_snapshots_drop_media_and_do_not_accept_old_actions() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    for hidden in [
        "off",
        "no-monitor",
        "locked",
        "fullscreen",
        "paused-island",
        "module-off",
        "video",
        "no-media",
    ] {
        let mut h = fixture();
        let mut env = Env::default();
        match hidden {
            "off" => h.app.settings.taskbar_music = false,
            "no-monitor" => h.app.displays.clear(),
            "locked" => env.screen_locked = true,
            "fullscreen" => env.fullscreen_hidden = true,
            "paused-island" => h.app.interaction.pause(),
            "module-off" => h.app.set_page_visible(MUSIC_PAGE, false),
            "video" => {
                h.media.playback_type = MediaKind::Video;
                h.frame(vec![]);
            }
            "no-media" => {
                h.media = NowPlaying::default();
                h.frame(vec![]);
            }
            _ => unreachable!(),
        }
        hidden_media(&h.app.taskbar_snapshot(&env));
        let page = h.app.page();
        let was_open = h.app.open;
        for action in [
            Action::Previous,
            Action::Toggle,
            Action::Next,
            Action::Details,
        ] {
            assert!(
                h.app.taskbar_action(action, SOURCE, TITLE, &env).is_none(),
                "{hidden} accepted {action:?}"
            );
        }
        assert_eq!(h.app.page(), page);
        assert_eq!(h.app.open, was_open);
    }
}

#[test]
fn taskbar_transport_targets_the_original_source_and_rejects_stale_native_clicks() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = fixture();
    let env = Env::default();
    let page = h.app.page();
    assert!(!h.app.open);
    for (action, expected) in [
        (Action::Previous, Transport::Prev),
        (Action::Toggle, Transport::Toggle),
        (Action::Next, Transport::Next),
    ] {
        let result = h.app.taskbar_action(action, SOURCE, TITLE, &env);
        assert!(
            matches!(result, Some(Cmd::MediaFor(transport, source)) if transport == expected && source == SOURCE)
        );
        assert_eq!(h.app.page(), page);
        assert!(!h.app.open, "taskbar transport must not expand the island");
    }
    h.app.taskbar_visible = false;
    assert!(
        h.app
            .taskbar_action(Action::Toggle, SOURCE, TITLE, &env)
            .is_none(),
        "native-hidden surfaces have no actionable playback controls"
    );
    h.app.taskbar_visible = true;
    h.media.source = "QQMusic.exe".into();
    h.frame(vec![]);
    assert!(h
        .app
        .taskbar_action(Action::Toggle, SOURCE, TITLE, &env)
        .is_none());
    assert!(
        matches!(h.app.taskbar_action(Action::Toggle, "QQMusic.exe", TITLE, &env), Some(Cmd::MediaFor(Transport::Toggle, source)) if source == "QQMusic.exe")
    );
    h.media.title = "切换后的另一首歌".into();
    h.frame(vec![]);
    assert!(h
        .app
        .taskbar_action(Action::Next, "QQMusic.exe", TITLE, &env)
        .is_none());
    assert!(!h.app.open);
}

#[test]
fn taskbar_details_open_existing_music_page_and_preserve_all_dock_placement_and_volume() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    for dock in Dock::ALL {
        let mut h = fixture();
        h.app.settings.dock = dock;
        h.app.settings.island_offset = -85;
        h.app.settings.island_size = 125;
        h.app.settings.display_id = "left".into();
        h.app.show_page(WEATHER_PAGE);
        h.app.collapse_for_capture();
        h.app.music_volume_ui = Some((61, false));
        h.app.volume_ui = Some((34, false));
        let placement = (
            h.app.settings.dock,
            h.app.settings.island_offset,
            h.app.settings.island_size,
            h.app.settings.display_id.clone(),
        );
        let pages = (h.app.settings.page_order, h.app.settings.visible_pages);
        assert!(h
            .app
            .taskbar_action(Action::Details, SOURCE, TITLE, &Env::default())
            .is_none());
        assert!(h.app.open);
        assert_eq!(h.app.page(), MUSIC_PAGE);
        assert!(!h.app.settings_open);
        assert_eq!(
            (
                h.app.settings.dock,
                h.app.settings.island_offset,
                h.app.settings.island_size,
                h.app.settings.display_id.clone()
            ),
            placement
        );
        assert_eq!(
            (h.app.settings.page_order, h.app.settings.visible_pages),
            pages
        );
        assert_eq!(h.app.music_volume_ui, Some((61, false)));
        assert_eq!(h.app.volume_ui, Some((34, false)));
        assert!(h.cmds.iter().all(|command| !matches!(
            command,
            Cmd::Media(_) | Cmd::MediaFor(..) | Cmd::MusicVolume(..)
        )));
    }
}

#[test]
fn taskbar_lyric_polling_accelerates_only_for_actual_visible_playing_lyrics() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = fixture();
    // Exercise the real polling gate. Visible branches below seed synchronized
    // lyrics for this exact key, so no native or network query is necessary.
    h.app.opts.fetch_lyrics = true;
    h.app.settings.dock = Dock::Left;
    h.app.taskbar_visible = false;
    h.frame(vec![]);
    assert_eq!(h.app.media_poll_interval(), crate::smtc::POLL_BACKGROUND);
    assert!(
        h.app.ly.lyrics.is_none(),
        "hidden taskbar does not retain a taskbar-only lyric session"
    );
    h.app.taskbar_visible = true;
    set_lyrics(&mut h, "[00:00]只在任务栏显示的同步歌词");
    h.frame(vec![]);
    assert_eq!(h.app.media_poll_interval(), crate::smtc::POLL_LYRICS);
    assert_eq!(
        h.app.taskbar_snapshot(&Env::default()).lyric.as_deref(),
        Some("只在任务栏显示的同步歌词")
    );
    assert!(h.app.ly.lyrics.is_some());
    h.app.settings.taskbar_lyrics = false;
    h.frame(vec![]);
    assert_eq!(h.app.media_poll_interval(), crate::smtc::POLL_BACKGROUND);
    assert!(h.app.ly.lyrics.is_none());
    h.app.settings.taskbar_lyrics = true;
    h.media.playing = false;
    h.frame(vec![]);
    assert_eq!(h.app.media_poll_interval(), crate::smtc::POLL_BACKGROUND);
    h.media.playing = true;
    h.app.settings.taskbar_music = false;
    h.frame(vec![]);
    assert_eq!(h.app.media_poll_interval(), crate::smtc::POLL_BACKGROUND);
    h.app.show_page(MUSIC_PAGE);
    assert_eq!(
        h.app.media_poll_interval(),
        crate::smtc::POLL_FAST,
        "the original expanded music page keeps its existing polling behaviour"
    );
    assert!(h.app.ly.rx.is_none());
}

#[test]
fn taskbar_snapshot_uses_selected_monitor_and_capture_exclusion_survives_hiding() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut h = fixture();
    let env = Env::default();
    let selected = h.app.taskbar_snapshot(&env);
    assert_eq!(
        selected.monitor,
        Some(PixelRect {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080
        })
    );
    h.app.settings.display_id = "primary".into();
    h.app.settings.skin = Skin::Cream;
    h.app.settings.accent_color = Some([198, 128, 72]);
    let light = h.app.taskbar_snapshot(&env);
    assert_eq!(
        light.monitor,
        Some(PixelRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080
        })
    );
    assert!(!light.dark);
    assert_eq!(light.accent, Some([198, 128, 72]));
    assert!(!light.exclude_from_capture);
    h.app.capture_exclusion_request = Some(true);
    assert!(h.app.taskbar_snapshot(&env).exclude_from_capture);
    assert!(
        !h.app.settings.exclude_from_capture,
        "pending native exclusion must not overwrite the saved preference"
    );
    let locked = Env {
        screen_locked: true,
        ..Default::default()
    };
    let hidden = h.app.taskbar_snapshot(&locked);
    hidden_media(&hidden);
    assert!(
        hidden.exclude_from_capture,
        "hiding media must not drop the native capture exclusion state"
    );
    h.app.capture_exclusion_request = None;
    #[cfg(all(windows, feature = "sdk-material"))]
    {
        h.app.material_capture_forced = true;
        assert!(h.app.taskbar_snapshot(&env).exclude_from_capture);
        assert!(h.app.taskbar_snapshot(&locked).exclude_from_capture);
        assert!(!h.app.settings.exclude_from_capture);
        h.app.material_capture_forced = false;
    }
    h.app.settings.exclude_from_capture = true;
    let hidden = h.app.taskbar_snapshot(&locked);
    hidden_media(&hidden);
    assert!(hidden.exclude_from_capture);
}
