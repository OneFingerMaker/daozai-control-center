//! The taskbar consumes the island's existing media and lyric state.
use crate::{app::{App,Cmd,Env,MUSIC_PAGE},model::Skin,smtc::Transport,
    taskbar_geometry::PixelRect,taskbar_music::{Action,Snapshot}};

impl App {
    pub(crate) fn taskbar_status_hint(&self)->&'static str {
        use crate::taskbar_geometry::Availability;
        if !cfg!(windows) {return crate::tr!("任务栏模式需要 Windows 11。", "Taskbar mode requires Windows 11.");}
        if self.interaction.paused {return crate::tr!("已随岛仔暂停，恢复后继续显示。", "Paused with the island. Resume to show taskbar music.");}
        if self.media.title.is_empty() {return crate::tr!("等待音乐播放；暂无歌曲时不占用任务栏。", "Waiting for music. No taskbar space is occupied without a track.");}
        match self.taskbar_status {
            Availability::Ready(_)=>crate::tr!("已连接当前屏幕任务栏，悬停显示播控。", "Connected to this display's taskbar. Hover for playback controls."),
            Availability::Unsupported=>crate::tr!("任务栏模式需要 Windows 11。", "Taskbar mode requires Windows 11."),
            Availability::TaskbarHidden=>crate::tr!("任务栏当前收起或被遮挡，显示后自动恢复。", "The taskbar is retracted or covered. Music returns when it is visible."),
            Availability::NoSpace=>crate::tr!("没有足够的任务栏空白，已暂时收起。", "There is not enough free taskbar space. Music is hidden for now."),
            Availability::Unavailable=>crate::tr!("入口暂不可用，请确认任务栏可见并检查截图隐藏设置。", "Taskbar music is unavailable. Check taskbar visibility and capture protection settings."),
        }
    }

    pub(crate) fn taskbar_lyrics_requested(&self)->bool {
        self.settings.taskbar_music && self.settings.taskbar_lyrics && self.module_on(MUSIC_PAGE) && self.media.playing
    }

    pub fn taskbar_snapshot(&self,env:&Env)->Snapshot {
        let excluded=self.settings.exclude_from_capture||self.capture_exclusion_request==Some(true);
        #[cfg(all(windows,feature="sdk-material"))]
        let excluded=excluded||self.material_capture_forced;
        let hidden=||Snapshot{exclude_from_capture:excluded,..Default::default()};
        if !self.settings.taskbar_music || !self.module_on(MUSIC_PAGE) || !self.media.is_music()
            || self.media.title.trim().is_empty() || env.screen_locked || env.fullscreen_hidden
            || self.interaction.paused || crate::resources::GUARD.tripped() {
            return hidden();
        }
        let monitor=crate::display_layout::selected(&self.displays,&self.settings.display_id).map(|display|{
            let b=display.bounds;PixelRect{left:b.left,top:b.top,right:b.right,bottom:b.bottom}
        });
        let Some(monitor)=monitor else {return hidden();};
        let bounded=|s:&str|s.chars().take(240).collect::<String>();
        let lyric=if self.settings.taskbar_lyrics && self.media.playing {
            self.current_music_lyric().map(|(_,line)|bounded(line))
        }else{None};
        Snapshot {
            visible:true,monitor:Some(monitor),source:self.media.source.clone(),
            title:bounded(&self.media.title),artist:bounded(&self.media.artist),lyric,
            playing:self.media.playing,
            dark:!matches!(self.effective_skin(),Skin::Cream|Skin::GlassLight),
            exclude_from_capture:excluded,
            accent:self.music_appearance.tint().map(|t|{let [r,g,b,_]=t.to_srgba_unmultiplied();[r,g,b]}).or(self.settings.accent_color),
        }
    }

    /// Revalidate queued native clicks before routing them to the original controls.
    pub fn taskbar_action(&mut self,action:Action,source:&str,title:&str,env:&Env)->Option<Cmd> {
        let current=self.taskbar_snapshot(env);
        if !current.visible || !self.taskbar_visible || current.source!=source || current.title!=title {return None;}
        let transport=match action {
            Action::Details=>{self.show_page(MUSIC_PAGE);return None;}
            Action::Previous|Action::Next=>{
                self.music_restart_at=Some(self.t);self.music_seek_ui=None;
                if action==Action::Previous{Transport::Prev}else{Transport::Next}
            }
            Action::Toggle=>Transport::Toggle,
        };
        Some(Cmd::MediaFor(transport,source.to_owned()))
    }
}
