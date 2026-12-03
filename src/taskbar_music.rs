//! Shared content and hit layout for the native taskbar music surface.
//! Coordinates are logical points inside the already reserved safe slot.

use std::time::Duration;

pub const HEIGHT: f32 = 32.0;
pub const HOVER_DELAY: Duration = Duration::from_millis(160);
pub const CONTROL_MAX_WIDTH: f32 = 32.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub visible: bool,
    pub monitor: Option<crate::taskbar_geometry::PixelRect>,
    pub source: String,
    pub title: String,
    pub artist: String,
    pub lyric: Option<String>,
    pub playing: bool,
    pub dark: bool,
    pub exclude_from_capture: bool,
    pub accent: Option<[u8; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Previous,
    Toggle,
    Next,
    Details,
}

/// Three controls occupy the left edge; at least a quarter remains for details.
/// The native painter uses the same width as `hit`, including narrow slots.
pub fn control_width(width: f32, height: f32) -> f32 {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return 0.0;
    }
    CONTROL_MAX_WIDTH.min(height).min(width / 4.0)
}

/// Summary clicks open the existing music page. Hover controls replace content
/// inside the same bounds; they never enlarge the taskbar's reserved slot.
pub fn hit(width: f32, height: f32, x: f32, y: f32, controls: bool) -> Option<Action> {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0
        || !(0.0..width).contains(&x) || !(0.0..height).contains(&y)
    {
        return None;
    }
    if !controls {
        return Some(Action::Details);
    }
    let button = control_width(width, height);
    Some(if x < button {
        Action::Previous
    } else if x < button * 2.0 {
        Action::Toggle
    } else if x < button * 3.0 {
        Action::Next
    } else {
        Action::Details
    })
}

/// Two plain-text lines for native DrawText: a current lyric or track title,
/// followed by artist/playback status. Paused tracks use their title rather
/// than presenting a stopped lyric as the current line.
pub fn text(snapshot: &Snapshot) -> (&str, String) {
    let title = snapshot.title.trim();
    if title.is_empty() {
        return (
            crate::tr!("暂无音乐", "No music playing"),
            crate::tr!("打开音乐应用，播放一首歌", "Play a song in your music app").into(),
        );
    }
    let artist = snapshot.artist.trim();
    let primary = if snapshot.playing {
        snapshot.lyric.as_deref().map(str::trim).filter(|line| !line.is_empty()).unwrap_or(title)
    } else {
        title
    };
    let secondary = if snapshot.playing {
        if artist.is_empty() { crate::tr!("正在播放", "Playing").into() } else { artist.to_owned() }
    } else if artist.is_empty() {
        crate::tr!("已暂停", "Paused").into()
    } else {
        format!("{} · {artist}", crate::tr!("已暂停", "Paused"))
    };
    (primary, secondary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_and_hover_share_bounds_and_keep_details_separate() {
        for (width, height) in [(236.0, 32.0), (120.0, 32.0), (60.0, 24.0)] {
            let button = control_width(width, height);
            assert!(button > 0.0 && button <= CONTROL_MAX_WIDTH);
            for (index, action) in [Action::Previous, Action::Toggle, Action::Next].into_iter().enumerate() {
                let x = button * (index as f32 + 0.5);
                assert_eq!(hit(width, height, x, height / 2.0, true), Some(action));
                assert_eq!(hit(width, height, x, height / 2.0, false), Some(Action::Details));
            }
            assert_eq!(hit(width, height, button, 0.0, true), Some(Action::Toggle));
            assert_eq!(hit(width, height, button * 2.0, 0.0, true), Some(Action::Next));
            assert_eq!(hit(width, height, button * 3.0, 0.0, true), Some(Action::Details));
            assert_eq!(hit(width, height, width - 0.1, height / 2.0, true), Some(Action::Details));
            for (x, y) in [(-0.1, 0.0), (width, 0.0), (0.0, -0.1), (0.0, height), (f32::NAN, 0.0)] {
                assert_eq!(hit(width, height, x, y, true), None);
            }
        }
    }

    #[test]
    fn invalid_slots_have_no_controls_or_hit_region() {
        for (width, height) in [(0.0, 32.0), (-1.0, 32.0), (236.0, 0.0), (f32::INFINITY, 32.0), (236.0, f32::NAN)] {
            assert_eq!(control_width(width, height), 0.0);
            assert_eq!(hit(width, height, 0.0, 0.0, false), None);
        }
    }

    #[test]
    fn text_uses_live_lyrics_and_preserves_track_summary_when_paused() {
        let mut snapshot = Snapshot {
            title: " Track ".into(),
            artist: " Artist ".into(),
            lyric: Some(" Current lyric ".into()),
            playing: true,
            ..Default::default()
        };
        assert_eq!(text(&snapshot), ("Current lyric", "Artist".to_owned()));
        snapshot.lyric = Some(" \n ".into());
        assert_eq!(text(&snapshot), ("Track", "Artist".to_owned()));
        snapshot.lyric = None;
        assert_eq!(text(&snapshot), ("Track", "Artist".to_owned()));
        snapshot.lyric = Some("Stopped lyric".into());
        snapshot.playing = false;
        assert_eq!(text(&snapshot), ("Track", format!("{} · Artist", crate::tr!("已暂停", "Paused"))));
        snapshot.artist.clear();
        assert_eq!(text(&snapshot), ("Track", crate::tr!("已暂停", "Paused").to_owned()));
        snapshot.playing = true;
        snapshot.lyric = None;
        assert_eq!(text(&snapshot), ("Track", crate::tr!("正在播放", "Playing").to_owned()));
        snapshot.title.clear();
        snapshot.lyric = Some("Stale lyric".into());
        assert_eq!(text(&snapshot).0, crate::tr!("暂无音乐", "No music playing"));
    }
}
