//! 设置、通知队列与岛仔表情。
use crate::settings_theme::color as settings_color;
use crate::app::{App, Cmd, Env, NotificationSound, Phase, HUD_TRACK_W, HUD_TRACK_X, HUD_W};
use crate::paint::{Card, H};
use crate::theme::{self, size, W};
use eframe::egui::{self, Color32, Rect};
use std::borrow::Cow;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AlertSource {
    Internal,
    MailCode(String,u32),
    Messenger(crate::app::Messenger),
    External(String),
    #[cfg(windows)]
    Plugin { source: String, id: String },
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum HealthReminder {Water,Sit}
impl HealthReminder {
    pub(crate) const ALL:[Self;2]=[Self::Water,Self::Sit];
    pub(crate) fn title(self)->&'static str {match self {Self::Water=>"喝水时间到了",Self::Sit=>crate::app::SIT_TITLE}}
    pub(crate) fn label(self)->&'static str {
        match self {
            Self::Water=>crate::tr!("待喝水", "Drink Water"),
            Self::Sit=>crate::tr!("待活动", "Stand Up"),
        }
    }
    pub(crate) fn id(self)->&'static str {match self {Self::Water=>"health-water",Self::Sit=>"health-sit"}}
    pub(crate) fn icon(self,c:&Card,x:f32,y:f32,scale:f32) {
        let c=&c.scaled(x,y,scale);
        match self {
            Self::Water=>{
                c.poly(&[(x-7.0,y-1.0),(x+5.0,y-1.0),(x+3.5,y+8.0),(x-5.5,y+8.0)],theme::BLUE);
                c.path(&[(x-9.0,y-10.0),(x-6.5,y+9.0),(x+4.5,y+9.0),(x+7.0,y-10.0)],1.6,theme::CYAN);
                c.seg((x-9.0,y-10.0),(x+7.0,y-10.0),1.6,theme::CYAN);
                c.path(&[(x+6.5,y-6.0),(x+10.5,y-6.0),(x+11.5,y-3.0),(x+10.0,y+2.0),(x+5.5,y+3.0)],1.6,theme::CYAN);
                c.seg((x-5.0,y-6.5),(x-4.2,y-2.5),1.0,Color32::from_white_alpha(170));
            },
            Self::Sit=>crate::paint::chair(c,x,y,0.6,theme::SOFT_GREEN),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Alert {
    pub notice_id: u64,
    pub title: String,
    pub source: AlertSource,
    pub body: String,
    pub page: usize,
    pub at: f64,
    pub duration: f64,
    pub bluetooth: Option<(crate::bt::DeviceKind, bool)>,
    pub meeting: Option<(crate::mail::Meeting, String)>,
    pub unread: Option<crate::app::Unread>,
}
impl Alert {
    pub(crate) fn health(&self)->Option<HealthReminder> {
        if self.source!=AlertSource::Internal{return None;}
        HealthReminder::ALL.into_iter().find(|kind|self.title==kind.title())
    }
    pub(crate) fn messenger(&self)->Option<crate::app::Messenger>{
        match &self.source {
            AlertSource::Messenger(client)=>Some(*client),
            AlertSource::External(id)=>crate::app::Messenger::from_notification_id(id).filter(|client|client.adapter().capture==crate::messenger::Capture::SystemToast),
            _=>None,
        }
    }
    pub(crate) fn is_hud(&self)->bool {self.source==AlertSource::Internal && matches!(self.title.as_str(),"系统音量"|"大写锁定"|"键盘输入语言"|"网络连接"|"电源已连接"|"已切换电池供电"|"蓝牙设备")}

    pub(crate) fn display_title(&self)->&str {
        match self.source {
            AlertSource::Internal | AlertSource::MailCode(..)=>App::notification_title(&self.title),
            AlertSource::Messenger(client)=>messenger_display_name(client),
            _=>&self.title,
        }
    }

    pub(crate) fn display_body(&self)->Cow<'_, str> {
        match self.source {
            AlertSource::Internal=>App::notification_body(&self.title,&self.body),
            AlertSource::Messenger(client) if self.body.starts_with("有新消息 · 请到")=>{
                let name=messenger_display_name(client);
                Cow::Owned(crate::tr!("有新消息 · 请到{name}查看", "New message · Open {name} to view";))
            }
            _=>Cow::Borrowed(&self.body),
        }
    }
}

fn messenger_display_name(client:crate::app::Messenger)->&'static str {
    use crate::app::Messenger::*;
    match client {
        Wechat=>crate::tr!("微信", "WeChat"),
        Qq=>"QQ",
        WeCom=>crate::tr!("企业微信", "WeCom"),
        Feishu=>crate::tr!("飞书", "Feishu"),
        DingTalk=>crate::tr!("钉钉", "DingTalk"),
    }
}

fn network_hud_text(text:&str)->&str {
    match text {
        "网络"=>crate::tr!("网络", "Network"),
        "以太网"=>crate::tr!("以太网", "Ethernet"),
        "网络已连接"=>crate::tr!("网络已连接", "Connected"),
        "网络已断开"=>crate::tr!("网络已断开", "Disconnected"),
        _=>text,
    }
}

fn bluetooth_hud_status(status:&str)->&str {
    match status {
        "已连接"=>crate::tr!("已连接", "Connected"),
        "已断开"=>crate::tr!("已断开", "Disconnected"),
        "开始充电"=>crate::tr!("开始充电", "Charging"),
        "已充满，可以拔掉了"=>crate::tr!("已充满，可以拔掉了", "Fully Charged · Unplug Anytime"),
        "电量即将耗尽，请尽快充电"=>crate::tr!("电量即将耗尽，请尽快充电", "Battery Critical · Charge Now"),
        "电量偏低"=>crate::tr!("电量偏低", "Low Battery"),
        _=>status,
    }
}

fn reminder_module(title:&str)->Option<usize> {
    use crate::app::*;
    match title {
        "岛仔已暂停音乐功能"=>Some(MUSIC_PAGE),
        "专注计时"=>Some(FOCUS_PAGE),
        "喝水时间到了"|SIT_TITLE|"今日饮水目标达成"=>Some(WATER_PAGE),
        "待办到时间了"=>Some(TODO_PAGE),
        "新邮件"=>Some(MAIL_PAGE),
        "会议提醒"=>Some(CALENDAR_PAGE),
        _=>None,
    }
}

fn mail_invitation(title:&str,body:&str)->bool {
    title=="会议提醒" && body.ends_with(" · 邮件邀请")
}

fn bluetooth_notice_content(body:&str)->(&str,&str,Option<u8>){
    if let Some(name)=body.strip_suffix(" · 已断开") {return (name,"已断开",None);}
    if body=="已断开连接" {return ("蓝牙设备","已断开",None);}
    if let Some((name,level))=body.rsplit_once(" · 电量 ") {
        if let Some(level)=level.strip_suffix('%').and_then(|s|s.parse::<u8>().ok()).filter(|v|*v<=100){
            return (name,"已连接",Some(level));
        }
    }
    // 电量事件：「名称 · 开始充电 · 64%」。
    if let Some((rest,level))=body.rsplit_once(" · ") {
        if let (Some(level),Some((name,status)))=(level.strip_suffix('%').and_then(|s|s.parse::<u8>().ok()).filter(|v|*v<=100),rest.rsplit_once(" · ")) {
            return (name,status,Some(level));
        }
    }
    (body,"已连接",None)
}

/// 每种设备一个图标；入耳、骨传导、耳夹等各有外形，AirPods 系列按带杆样式单独画。
pub(crate) fn device_icon_source(kind: crate::bt::DeviceKind) -> egui::ImageSource<'static> {
    use crate::bt::DeviceKind::*;
    match kind {
        Headphones=>egui::include_image!("../assets/device-icons/headphones-round-bold.svg"),
        Earbuds=>egui::include_image!("../assets/device-icons/earbuds.svg"),
        EarbudsStem=>egui::include_image!("../assets/device-icons/earbuds-stem.svg"),
        EarbudsStemTips=>egui::include_image!("../assets/device-icons/earbuds-stem-tips.svg"),
        OpenEar=>egui::include_image!("../assets/device-icons/open-ear.svg"),
        Bone=>egui::include_image!("../assets/device-icons/bone.svg"),
        HearingAid=>egui::include_image!("../assets/device-icons/hearing-aid.svg"),
        Speaker=>egui::include_image!("../assets/device-icons/speaker-bold.svg"),
        Mic=>egui::include_image!("../assets/device-icons/mic.svg"),
        Keyboard=>egui::include_image!("../assets/device-icons/keyboard-bold.svg"),
        Mouse=>egui::include_image!("../assets/device-icons/mouse-bold.svg"),
        Trackpad=>egui::include_image!("../assets/device-icons/trackpad.svg"),
        Pen=>egui::include_image!("../assets/device-icons/pen.svg"),
        Presenter=>egui::include_image!("../assets/device-icons/presenter.svg"),
        Remote=>egui::include_image!("../assets/device-icons/remote.svg"),
        Gamepad=>egui::include_image!("../assets/device-icons/gamepad-bold.svg"),
        JoyCon=>egui::include_image!("../assets/device-icons/joycon.svg"),
        Phone=>egui::include_image!("../assets/device-icons/smartphone-bold.svg"),
        Tablet=>egui::include_image!("../assets/device-icons/tablet.svg"),
        Watch=>egui::include_image!("../assets/device-icons/watch.svg"),
        Band=>egui::include_image!("../assets/device-icons/band.svg"),
        Health=>egui::include_image!("../assets/device-icons/health.svg"),
        Receiver24G=>egui::include_image!("../assets/device-icons/usb-receiver.svg"),
        Other=>egui::include_image!("../assets/device-icons/bluetooth-linear.svg"),
    }
}
pub(crate) const ALL_DEVICE_KINDS:[crate::bt::DeviceKind;24]={
    use crate::bt::DeviceKind::*;
    [Headphones,Earbuds,EarbudsStem,EarbudsStemTips,OpenEar,Bone,HearingAid,Speaker,Mic,Keyboard,Mouse,Trackpad,Pen,Presenter,Remote,Gamepad,JoyCon,Phone,Tablet,Watch,Band,Health,Receiver24G,Other]
};
pub(crate) fn device_icon(c: &Card, kind: crate::bt::DeviceKind, x: f32, y: f32, size: f32) {
    device_icon_tinted(c,kind,x,y,size,Color32::WHITE);
}
pub(crate) fn device_icon_tinted(c: &Card, kind: crate::bt::DeviceKind, x: f32, y: f32, size: f32, tint: Color32) {
    let icon=device_icon_source(kind);
    let rect=c.rect(x,y,size,size);
    let egui::ImageSource::Bytes{uri,bytes}=icon else{return};
    let pixels=(rect.width()*c.ui.ctx().pixels_per_point()).ceil() as u32;
    let icon=egui::Image::from_bytes(format!("{uri}/{pixels}.svg"),bytes);
    if let Ok(egui::load::TexturePoll::Ready { texture })=icon.fit_to_exact_size(rect.size()).load_for_size(c.ui.ctx(),rect.size()) {
        crate::skin_paint::mark_monochrome(texture.id);
        c.painter.image(texture.id,rect,Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.0,1.0)),tint);
    }
}

pub(crate) use crate::pet::PetState;

pub(crate) fn notice_badge(c:&Card,x:f32,y:f32,a:&Alert){
    if a.source==AlertSource::Internal && a.title=="蓝牙设备"{
        c.circle(x,y,11.0,if a.body.contains("已断开"){Color32::from_gray(95)}else{theme::BLUE});
        device_icon(c,a.bluetooth.map_or(crate::bt::DeviceKind::Other,|v|v.0),x-7.5,y-7.5,15.0);
    }else{notice_icon(&c.scaled(x,y,0.85),x,y,a);}
}
pub(crate) fn messenger_icon(c:&Card,x:f32,y:f32,source:crate::app::Messenger){(source.adapter().paint_icon)(c,x,y);}
fn notice_icon(c:&Card,x:f32,y:f32,a:&Alert) {
    if a.source!=AlertSource::Internal{crate::paint::bell(c,x,y,theme::WHITE,0.0);return;}
    match a.title.as_str() {
        "系统音量"=>{
            c.poly(&[(x-9.0,y-3.0),(x-5.0,y-3.0),(x,y-7.0),(x,y+7.0),(x-5.0,y+3.0),(x-9.0,y+3.0)],theme::WHITE);
            c.arc(x,y,5.0,-0.8,0.8,1.5,theme::WHITE);c.arc(x,y,8.0,-0.7,0.7,1.3,theme::WHITE);
        },
        "大写锁定"=>{
            let ink=if a.body=="已开启"{theme::GREEN}else{theme::GRAY};
            c.poly(&[(x-8.0,y-1.0),(x,y-9.0),(x+8.0,y-1.0)],ink);
            c.fill(x-3.0,y-1.5,6.0,6.5,0.5,ink);
            c.fill(x-4.0,y+7.0,8.0,2.0,0.8,ink);
        },
        "键盘输入语言"=>{
            c.stroke(x-10.0,y-8.5,20.0,17.0,4.0,1.2,theme::GRAY);
            let label=match a.body.as_str(){"中文"=>crate::tr!("中", "ZH"),"英语"=>"EN",_=>"Aa"};
            c.centered_text(x,y,label,if label=="EN"{9.0}else{11.0},W::Semibold,theme::WHITE,H::Center);
        },
        "网络连接"=>{
            let connected=a.body.contains("已连接");
            let ink=if connected{theme::GREEN}else{theme::GRAY};
            if a.body.starts_with("Wi-Fi") {
                for r in [4.0,8.0,12.0]{c.arc(x,y+6.0,r,-2.35,-0.79,1.7,ink);}
                c.circle(x,y+6.0,1.6,ink);
            }else if a.body.starts_with("以太网") {
                c.stroke(x-8.0,y-8.0,16.0,14.0,2.5,1.6,ink);
                for dx in [-4.0,-1.3,1.3,4.0]{c.seg((x+dx,y-5.0),(x+dx,y-1.0),1.2,ink);}
                c.path(&[(x-4.0,y+6.0),(x-4.0,y+9.0),(x+4.0,y+9.0),(x+4.0,y+6.0)],1.6,ink);
            }else{
                c.ring(x,y,8.0,1.4,ink);c.seg((x-8.0,y),(x+8.0,y),1.0,ink);
                c.stroke(x-3.5,y-8.0,7.0,16.0,3.5,1.0,ink);
            }
            if !connected{c.seg((x-8.0,y-8.0),(x+9.0,y+9.0),2.0,theme::WHITE);}
        },
        "电源已连接"|"已切换电池供电"|"电量偏低"=>{
            let low=a.title=="电量偏低";let ink=if low{theme::RED_TOP}else if a.title=="电源已连接"{theme::GREEN}else{theme::WHITE};
            c.stroke(x-11.0,y-6.0,20.0,12.0,3.0,1.5,ink);c.fill(x+10.0,y-2.5,2.0,5.0,0.8,ink);
            if low{c.fill(x-8.0,y-3.5,3.5,7.0,1.0,ink);}
            else if a.title=="电源已连接"{
                c.poly(&[(x,y-4.5),(x-4.0,y+0.8),(x+0.5,y+0.8)],ink);
                c.poly(&[(x+0.5,y-0.8),(x+4.0,y-0.8),(x-1.0,y+4.5)],ink);
            }else{c.fill(x-8.0,y-3.5,12.0,7.0,1.0,ink);}
        },
        "喝水时间到了"=>HealthReminder::Water.icon(c,x,y,1.0),
        crate::app::SIT_TITLE=>HealthReminder::Sit.icon(c,x,y,1.0),
        "待办到时间了"=>crate::paint::checklist(c,x,y,23.0,Color32::from_rgb(190,180,255),Color32::from_rgb(43,35,66)),
        "会议提醒"=>{
            let label=a.meeting.as_ref().map(|(_,source)|source.as_str()).unwrap_or("");
            let source=if label=="本机日程"{crate::calendar_ui::Source::Local}else if label.starts_with("邮件"){crate::calendar_ui::Source::Mail("")}
                else{crate::calendar_ui::Source::Calendar(crate::calendar::Provider::ALL.into_iter().find(|provider|provider.chinese_label()==label))};
            crate::calendar_ui::source_icon(c,source,x-14.0,y-14.0,28.0);
        },
        "专注计时"=>crate::paint::stopwatch(&c.scaled(x,y,0.65),x,y,8.0,0.0,theme::RED_TOP),
        _=>crate::paint::bell(&c.scaled(x,y,1.7),x,y,theme::GRAY,0.0),
    }
}

impl App {
    pub fn notification_title(title:&str)->&str {
        match title {
            "系统音量"=>crate::tr!("系统音量", "Volume"),
            "大写锁定"=>crate::tr!("大写锁定", "Caps Lock"),
            "键盘输入语言"=>crate::tr!("键盘输入语言", "Input Language"),
            "网络连接"=>crate::tr!("网络连接", "Network"),
            "电源已连接"=>crate::tr!("电源已连接", "Power Connected"),
            "已切换电池供电"=>crate::tr!("已切换电池供电", "On Battery"),
            "蓝牙设备"=>crate::tr!("蓝牙设备", "Bluetooth Device"),
            "电量偏低"=>crate::tr!("电量偏低", "Low Battery"),
            "岛仔已暂停音乐功能"=>crate::tr!("岛仔已暂停音乐功能", "Daozai Paused Music Controls"),
            "专注计时"=>crate::tr!("专注计时", "Focus Timer"),
            "喝水时间到了"=>crate::tr!("喝水时间到了", "Time to Hydrate"),
            crate::app::SIT_TITLE=>crate::tr!("该起来活动了", "Time to Stand Up"),
            "今日饮水目标达成"=>crate::tr!("今日饮水目标达成", "Hydration Goal Reached"),
            "待办到时间了"=>crate::tr!("待办到时间了", "Task Due"),
            "新邮件"=>crate::tr!("新邮件", "New Email"),
            "会议提醒"=>crate::tr!("会议提醒", "Meeting Reminder"),
            "材质加载失败"=>crate::tr!("材质加载失败", "Couldn't Load Material"),
            _=>title,
        }
    }

    pub fn notification_body<'a>(title:&str,body:&'a str)->Cow<'a,str> {
        if !crate::locale::is_english() {return Cow::Borrowed(body);}
        let text=match (title,body) {
            ("大写锁定","已开启")=>"On",
            ("大写锁定","已关闭")=>"Off",
            ("键盘输入语言","中文")=>"Chinese",
            ("键盘输入语言","英语")=>"English",
            ("键盘输入语言","日语")=>"Japanese",
            ("键盘输入语言","韩语")=>"Korean",
            ("键盘输入语言","已切换")=>"Switched",
            ("系统音量","已静音" | "静音")=>"Muted",
            ("系统音量",_) if body.starts_with("音量 ")=>&body["音量 ".len()..],
            ("网络连接",_)=>{
                if let Some((kind,status))=body.split_once(" · ") {
                    return Cow::Owned(format!("{} · {}",network_hud_text(kind),network_hud_text(status)));
                }
                network_hud_text(body)
            }
            ("蓝牙设备",_)=>{
                if body=="已断开连接" {return Cow::Borrowed("Disconnected");}
                let (name,status,battery)=bluetooth_notice_content(body);
                let display_status=bluetooth_hud_status(status);
                if let Some(level)=battery {
                    return Cow::Owned(if status=="已连接" {
                        format!("{name} · Battery {level}%")
                    } else {
                        format!("{name} · {display_status} · {level}%")
                    });
                }
                if status=="已断开" {return Cow::Owned(format!("{name} · {display_status}"));}
                body
            }
            ("会议提醒",_)=>{
                if let Some((summary,source))=body.rsplit_once(" · ") {
                    let source=match source {
                        "本机日程"=>"Local Calendar",
                        "邮件邀请"=>"Email Invitation",
                        "日历"=>"Calendar",
                        source=>crate::calendar::Provider::ALL.into_iter()
                            .find(|provider|provider.chinese_label()==source)
                            .map(|provider|provider.label()).unwrap_or(source),
                    };
                    return Cow::Owned(format!("{summary} · {source}"));
                }
                body
            }
            _=>body,
        };
        Cow::Borrowed(text)
    }

    pub(crate) fn health_badges(&self)->Vec<HealthReminder> {
        if self.fullscreen_hidden || !self.module_on(crate::app::WATER_PAGE){return Vec::new();}
        HealthReminder::ALL.into_iter().filter(|kind|self.health_pending[*kind as usize]
            && (match kind {HealthReminder::Water=>self.water.remind,HealthReminder::Sit=>self.settings.sit_remind})
            && (self.open || !self.notice.as_ref().is_some_and(|a|a.health()==Some(*kind)))).collect()
    }
    pub(crate) fn confirm_health_reminder(&mut self,kind:HealthReminder) {
        self.health_pending[kind as usize]=false;
        crate::model::save_health_pending(self.health_pending);
        match kind {HealthReminder::Water=>self.last_reminder=self.t,HealthReminder::Sit=>self.sit_start=self.t}
        self.alerts.retain(|a|a.health()!=Some(kind));
        if self.notice.as_ref().is_some_and(|a|a.health()==Some(kind)){self.notice=None;}
        if self.hud_notice.as_ref().is_some_and(|a|a.health()==Some(kind)){self.hud_notice=None;}
    }
    pub(crate) fn phase_secs(&self, phase: Phase) -> f32 {
        (match phase {
            Phase::Focus => self.settings.focus_minutes,
            Phase::Rest => self.settings.rest_minutes,
        }) as f32
            * 60.0
    }
    /// 已连续久坐的分钟数。
    pub(crate) fn sat_minutes(&self) -> u32 {
        ((self.t - self.sit_start).max(0.0) / 60.0) as u32
    }
    /// 下一次久坐提醒的时刻：从上次确认或起身起算满 sit_minutes。
    pub(crate) fn sit_due(&self) -> f64 {
        self.sit_start + self.settings.sit_minutes as f64 * 60.0
    }
    /// 「起身了」：久坐计时归零。
    pub(crate) fn stood_up(&mut self) {
        self.confirm_health_reminder(HealthReminder::Sit);
        self.pet.react(PetState::Happy);
        self.say(crate::tr!("久坐计时已重新开始", "Sitting timer reset"));
    }
    /// 现在是否在午休免打扰时段内（支持跨午夜；起止相同视为未设置）。
    pub(crate) fn lunch_now(&self, env: &Env) -> bool {
        let (a, b) = (self.settings.lunch_start, self.settings.lunch_end);
        let m = env.hour() as u32 * 60 + env.minute();
        self.settings.lunch_rest && a != b && if a < b { m >= a && m < b } else { m >= a || m < b }
    }
    /// 喝水和久坐提醒此刻能否弹出：在提醒时段内，且不在午休。
    pub(crate) fn remind_window(&self, env: &Env) -> bool {
        self.water_hours(env.hour() as u32) && !self.lunch_now(env)
    }
    pub(crate) fn water_hours(&self, hour: u32) -> bool {
        let (a, b) = (self.settings.water_start, self.settings.water_end);
        if a == b {
            true
        } else if a < b {
            hour >= a && hour < b
        } else {
            hour >= a || hour < b
        }
    }
    pub(crate) fn pet_state(&self) -> PetState {
        if let Some((state, _)) = self.pet.reaction {
            state
        } else if self.pet.waking_until > self.t {
            PetState::Waking
        } else if self.pomo.running && self.pomo.phase == Phase::Focus {
            PetState::Focused
        } else if self.pet.worried {
            PetState::Worried
        } else if self.media.playing && self.media.is_music() {
            if self.notice.is_some() || self.hud_notice.is_some() {PetState::Awake}else{PetState::Music}
        } else if self.pet.hovered {
            PetState::Curious
        } else if self.idle_for() >= 180.0 {
            PetState::Sleeping
        } else if self.idle_for() >= self.opts.pet_idle {
            PetState::Dozing
        } else {
            PetState::Awake
        }
    }
    pub fn alert(
        &mut self,
        title: impl Into<String>,
        body: impl Into<String>,
        page: usize,
        system: bool,
    ) {
        let title = title.into();
        if title == "键盘输入语言" && !self.settings.input_language_hud {
            return;
        }
        let transient = matches!(
            title.as_str(),
            "系统音量" | "大写锁定" | "键盘输入语言" | "网络连接" | "电源已连接" | "已切换电池供电" | "蓝牙设备"
        );
        let a = Alert {notice_id:0,
            source: AlertSource::Internal,
            title,
            body: body.into(),
            page,
            at: self.t,
            duration: if transient { 2.5 } else { 8.0 },
            bluetooth: None,
            meeting: None,
            unread: None,
        };
        self.enqueue_alert(a, system);
    }
    pub(crate) fn meeting_alert(&mut self, meeting: crate::mail::Meeting, source: String, page: usize) {
        self.enqueue_alert(Alert {notice_id:0,
            source: AlertSource::Internal,
            title: "会议提醒".into(), body: format!("{} · {} · {}", meeting.title, meeting.at, source),
            page, at: self.t, duration: 12.0, bluetooth: None, meeting: Some((meeting, source)), unread: None,
        }, true);
    }
    pub(crate) fn new_mail_alert(&mut self, body: String) {
        self.alert("新邮件",body,crate::app::MAIL_PAGE,false);
        self.mail.bell_at=Some(self.t);
    }
    pub(crate) fn mail_code_alert(&mut self, account: String, uid: u32, body: String) {
        self.enqueue_alert(Alert {notice_id:0,
            source: AlertSource::MailCode(account,uid), title: "新邮件".into(), body,
            page: crate::app::MAIL_PAGE, at: self.t, duration: 8.0, bluetooth: None, meeting: None, unread: None,
        }, false);
    }
    pub(crate) fn bluetooth_alert(&mut self, device: &crate::bt::Device, connected: bool) {
        if !self.settings.bluetooth_notifications { return; }
        if connected && device.kind.is_audio() {
            self.alerts.retain(|a|a.title!="系统音量");
            if self.notice.as_ref().is_some_and(|a|a.title=="系统音量") {self.notice=None;}
        }
        let a = Alert {notice_id:0,
            source: AlertSource::Internal,
            title: "蓝牙设备".into(),
            body: if connected { device.summary() } else { format!("{} · 已断开", device.name) },
            page: 5, at: self.t, duration: 2.5,
            bluetooth: Some((device.kind, connected)),
            meeting: None,
            unread: None,
        };
        self.enqueue_alert(a, false);
    }
    pub(crate) fn enqueue_alert(&mut self, a: Alert, system: bool) {
        self.enqueue_alert_with_code(a,system,None);
    }
    fn enqueue_alert_with_code(&mut self, mut a: Alert, system: bool, code: Option<crate::notification_center::TransientCode>) {
        if a.source==AlertSource::Internal &&
            (reminder_module(&a.title).is_some_and(|page|!self.module_on(page))
                || mail_invitation(&a.title,&a.body)&&!self.module_on(crate::app::MAIL_PAGE)) {return;}
        if let Some(kind)=a.health() {
            if self.health_pending[kind as usize]{return;}
            self.health_pending[kind as usize]=true;
            crate::model::save_health_pending(self.health_pending);
        }
        // Legacy internal history remains the self-echo guard; the center preserves sources.
        if !a.is_hud() || a.title=="蓝牙设备" {a.notice_id=self.notification_center.record(&a,self.t,code);}
        if matches!(a.source,AlertSource::External(_)) {a.body=a.body.chars().filter(|c|!c.is_control()).take(300).collect();}
        // 通知仅保存在本次运行的内存中。
        if matches!(a.source, AlertSource::Internal | AlertSource::MailCode(..)) {
            self.history.push_front(Alert { source: AlertSource::Internal, ..a.clone() });
        }
        self.history.truncate(50);
        if self.notification_center.dnd {return;}
        if self.fullscreen_hidden && a.health().is_some(){return;}
        if self.settings.notifications {
            const MAX_PENDING_ALERTS: usize = 8;
            #[cfg(windows)]
            if let AlertSource::Plugin { source, .. } = &a.source {
                let pending = self.alerts.iter_mut().find(|alert| {
                    matches!(&alert.source, AlertSource::Plugin { source: current, .. } if current == source)
                });
                if let Some(pending) = pending {
                    *pending = a;
                } else if self.alerts.len() < MAX_PENDING_ALERTS {
                    self.alerts.push_back(a);
                }
                return;
            }
            if system && a.source==AlertSource::Internal && self.settings.system_notify {
                let sound = if !self.settings.sound { NotificationSound::Silent }
                    else if a.health().is_some() { NotificationSound::Health }
                    else { NotificationSound::System };
                self.pending.push(Cmd::Notify(a.title.clone(), a.body.clone(), sound));
            }
            let same_event=|old:&Alert| match (&a.meeting,&old.meeting) {
                (Some((next,_)),Some((previous,_)))=>crate::calendar::dedupe_key(next)==crate::calendar::dedupe_key(previous),
                _=>old.source==a.source && old.title==a.title && old.unread==a.unread && (a.is_hud() || old.body==a.body),
            };
            if a.source!=AlertSource::Internal || a.title != "蓝牙设备" { self.alerts.retain(|old| !same_event(old)); }
            if (a.source!=AlertSource::Internal || a.title != "蓝牙设备") && self.notice.as_ref().is_some_and(same_event) {
                self.notice = Some(a);
                return;
            }
            let index = self.alerts.len();
            #[cfg(windows)]
            let index = {
                if self.notice.as_ref().is_some_and(|alert| matches!(alert.source, AlertSource::Plugin { .. })) {
                    self.notice = None;
                }
                self.alerts.iter().position(|alert| matches!(alert.source, AlertSource::Plugin { .. })).unwrap_or(index)
            };
            self.alerts.insert(index, a);
            while self.alerts.len() > MAX_PENDING_ALERTS {
                #[cfg(windows)]
                if let Some(index) = self.alerts.iter().position(|alert| matches!(alert.source, AlertSource::Plugin { .. })) {
                    self.alerts.remove(index);
                    continue;
                }
                self.alerts.pop_front();
            }
        }
    }
    /// 清除模块尚在显示、排队或等待交给系统的提醒。跳转页码可能与其他提醒共用。
    pub(crate) fn clear_module_reminders(&mut self,page:usize) {
        let belongs=|title:&str,body:&str|reminder_module(title)==Some(page)
            || page==crate::app::MAIL_PAGE&&mail_invitation(title,body);
        let matches=|a:&Alert|matches!(a.source,AlertSource::Internal|AlertSource::MailCode(..))&&belongs(&a.title,&a.body);
        self.alerts.retain(|a|!matches(a));
        if self.notice.as_ref().is_some_and(matches){self.notice=None;}
        if self.hud_notice.as_ref().is_some_and(matches){self.hud_notice=None;}
        self.pending.retain(|cmd|!matches!(cmd,Cmd::Notify(title,body,_) if belongs(title,body)));
    }
    /// 该来源的所有账号都已查看。
    pub fn viewed_messenger(&mut self,source:crate::app::Messenger){
        self.pending_messengers.retain(|u|u.source!=source);
        self.clear_messenger_notices(source);
    }
    /// 只清已查看的账号；无法确认账号的 QQ 提醒由用户明确关闭。
    pub fn viewed_client(&mut self,source:crate::app::Messenger,pid:u32){
        self.pending_messengers.retain(|u|!u.viewed_by(source,pid));
        if pid!=0{self.clear_account_notices(source,pid);}
        if !source.adapter().keep_unidentified{self.clear_account_notices(source,0);}
        if !self.pending_messengers.iter().any(|u|u.source==source){self.clear_messenger_notices(source);}
    }
    pub fn confirm_messenger_open(&mut self,unread:crate::app::Unread,foreground:Option<(crate::app::Messenger,u32)>)->bool{
        if unread.pid==0 || foreground!=Some((unread.source,unread.pid)){return false;}
        self.viewed_client(unread.source,unread.pid);
        true
    }
    pub fn discard_unread(&mut self,unread:crate::app::Unread){
        if !self.pending_messengers.contains(&unread){return;}
        self.pending_messengers.retain(|current|*current!=unread);
        self.clear_account_notices(unread.source,unread.pid);
        if !self.pending_messengers.iter().any(|current|current.source==unread.source){self.clear_messenger_notices(unread.source);}
    }
    fn clear_account_notices(&mut self,source:crate::app::Messenger,pid:u32){
        let matches=|notice:&Alert|notice.unread.is_some_and(|u|u.source==source && u.pid==pid);
        self.alerts.retain(|notice|!matches(notice));
        if self.notice.as_ref().is_some_and(matches){self.notice=None;self.notification_bell_until=0.0;}
    }
    fn clear_messenger_notices(&mut self,source:crate::app::Messenger){
        self.alerts.retain(|a|a.messenger()!=Some(source));
        if self.notice.as_ref().is_some_and(|a|a.messenger()==Some(source)){self.notice=None;self.notification_bell_until=0.0;}
    }
    fn mark_messenger(&mut self,source:crate::app::Messenger,pid:u32,window:isize){
        if let Some(index)=self.pending_messengers.iter().position(|u|u.source==source && u.pid==pid){
            if window!=0 && self.pending_messengers[index].window!=window {
                self.pending_messengers[index].window=window;
                if source.adapter().capture==crate::messenger::Capture::Taskbar{
                    let unread=self.pending_messengers[index];
                    for alert in self.alerts.iter_mut().chain(self.notice.iter_mut()){
                        if alert.unread.is_some_and(|old|old.source==source && old.pid==pid){alert.unread=Some(unread);}
                    }
                }else{self.clear_account_notices(source,pid);}
            }
            return;
        }
        self.pending_messengers.push(crate::app::Unread{source,pid,window});
    }
    /// 横幅「查看」：跳到该来源最近一条未读的窗口。
    pub(crate) fn latest_unread(&self,source:crate::app::Messenger)->crate::app::Unread{
        self.pending_messengers.iter().rev().find(|u|u.source==source).copied().unwrap_or(crate::app::Unread::of(source))
    }
    pub fn receive_wechat_reminder(&mut self){self.receive_wechat_reminder_from(0,0);}
    /// 微信窗口闪动：`pid` 是该账号的进程，`window` 是闪动的窗口。
    pub fn receive_wechat_reminder_from(&mut self,pid:u32,window:isize){
        self.receive_messenger_reminder(crate::app::Unread{source:crate::app::Messenger::Wechat,pid,window});
    }
    pub fn receive_messenger_reminder(&mut self,unread:crate::app::Unread){
        let client=unread.source;
        if client.adapter().capture!=crate::messenger::Capture::Taskbar || !client.enabled(&self.settings){return;}
        let pending=self.pending_messengers.iter().any(|old|old.source==client && old.pid==unread.pid);
        self.mark_messenger(client,unread.pid,unread.window);
        if pending{return;}
        self.notification_bell_at=self.t;self.notification_bell_until=self.t+4.5;
        self.enqueue_alert(Alert{notice_id:0,source:AlertSource::Messenger(client),title:client.name().into(),body:format!("有新消息 · 请到{}查看",client.name()),page:usize::MAX,at:self.t,duration:4.5,bluetooth:None,meeting:None,unread:Some(unread)},false);
    }
    pub fn set_messenger_status(&mut self,client:crate::app::Messenger,status:String){self.messenger_statuses.insert(client,status);}
    pub fn messenger_status(&self,client:crate::app::Messenger)->&str{self.messenger_statuses.get(&client).map(String::as_str).unwrap_or("")}
    pub fn receive_notification(&mut self, app:String, id:String, body:String){
        self.receive_notification_from(app,id,body,None);
    }
    pub fn receive_notification_from(&mut self,app:String,id:String,body:String,unread:Option<crate::app::Unread>){
        if !self.settings.read_notifications || id.is_empty() || !crate::messenger::NotificationFilter::for_settings(&self.settings).allows(&id){return;}
        if crate::messenger::suppresses_toast(&app,&id,crate::messenger::toast_suppression(&self.settings)){return;}
        let client=crate::app::Messenger::from_notification_id(&id).filter(|client|client.adapter().capture==crate::messenger::Capture::SystemToast);
        let id=client.map(|client|client.adapter().notification_id.to_string()).unwrap_or(id);
        // 岛仔自己发出的系统提醒会被通知中心回传；已在历史里的同一内容不再入队，避免重复显示。
        if crate::messenger::Messenger::from_notification_id(&id).is_none() &&
            self.history.iter().any(|a|format!("{} · {}",a.title,a.body)==body
                || crate::locale::is_english() && format!("{} · {}",a.display_title(),a.display_body())==body){return;}
        if !self.notification_apps.observe(&id,&app) || !self.settings.notifications{return;}
        let unread=client.map(|client|unread.filter(|u|u.source==client && u.pid!=0).unwrap_or(crate::app::Unread::of(client)));
        if let Some(unread)=unread{self.mark_messenger(unread.source,unread.pid,unread.window);}
        self.notification_bell_at=self.t;
        self.notification_bell_until=self.t+4.5;
        let raw=body.chars().take(6000).collect::<String>();
        let detected=crate::otp::extract("",&raw,&[]);
        let lifetime=detected.as_ref().and_then(|code|crate::mail_privacy::explicit_lifetime("",&crate::otp::normalize(&raw),&code.text));
        let mut title=app.chars().filter(|c|!c.is_control()).take(80).collect::<String>();
        if let Some(code)=&detected {title=crate::mail_privacy::mask(&title,&code.text);}
        let preview=self.notification_preview_allowed(&id);
        let body=if preview {
            let text=raw.chars().filter(|c|!c.is_control() || *c=='\n').collect::<String>();
            let (safe_title,safe_body)=crate::mail_privacy::mask_notification(&title,&text);
            title=safe_title;
            safe_body
        }else{crate::tr!("收到新通知 · 内容已隐藏", "New notification · Preview hidden").into()};
        let code=detected.filter(|_|preview).map(|code|crate::notification_center::TransientCode::new(code.text,self.t,lifetime));
        self.enqueue_alert_with_code(Alert{notice_id:0,source:AlertSource::External(id),title,body,page:usize::MAX,at:self.t,duration:4.5,bluetooth:None,meeting:None,unread},false,code);
    }
    pub(crate) fn notification_preview_allowed(&self,id:&str)->bool{
        self.settings.notification_preview && !self.notification_apps.hide_preview(id)
    }
    /// 收紧隐私后只保留隐藏文案；重新打开预览也不能恢复先前的正文。
    pub(crate) fn redact_notification_previews(&mut self){
        let global=self.settings.notification_preview;
        let apps=&self.notification_apps;
        let settings=&self.settings;
        self.notification_center.revoke_codes(|alert|crate::notification_center_runtime::copy_allowed(settings,apps,alert));
        self.notification_center.redact(|alert|match &alert.source {
            AlertSource::External(id)=>global && !apps.hide_preview(id),
            _=>true,
        });
        for alert in self.alerts.iter_mut().chain(self.notice.iter_mut()).chain(self.hud_notice.iter_mut()).chain(self.history.iter_mut()) {
            if let AlertSource::External(id)=&alert.source {
                if !global || apps.hide_preview(id){alert.body=crate::tr!("收到新通知 · 内容已隐藏", "New notification · Preview hidden").into();}
            }
        }
    }
    pub(crate) fn set_notification_app_hide_preview(&mut self,id:&str,hide:bool){
        if self.notification_apps.set_hide_preview(id,hide){
            self.notification_apps.save();
            self.redact_notification_previews();
        }
    }
    pub fn reveal_messenger_notice(&mut self,unread:crate::app::Unread){
        if !unread.source.adapter().dismiss_unread || !self.pending_messengers.contains(&unread){return;}
        let body=if unread.pid==0{crate::tr!("消息账号暂无法确认", "Couldn't identify the account")}else{crate::tr!("暂时无法打开对应窗口", "Couldn't open the window")};
        if self.notification_dnd() {self.messenger_unavailable(body);return;}
        let source=if unread.source.adapter().capture==crate::messenger::Capture::Taskbar{AlertSource::Messenger(unread.source)}else{AlertSource::External(unread.source.adapter().notification_id.into())};
        self.notice=Some(Alert{notice_id:0,source,title:unread.source.name().into(),body:body.into(),page:usize::MAX,at:self.t,duration:4.5,bluetooth:None,meeting:None,unread:Some(unread)});
        self.notification_bell_at=self.t;self.notification_bell_until=self.t+4.5;
    }
    pub(crate) fn tick_alerts(&mut self) {
        self.notification_center.expire(self.t);
        if self.notification_center.dnd {self.silence_notification_delivery();}
        self.pending_messengers.retain(|u|u.source.enabled(&self.settings) && (u.source.adapter().capture!=crate::messenger::Capture::SystemToast
            || self.notification_apps.items.iter().any(|(key,_,on)|key==u.source.adapter().notification_id && *on)));
        let allowed=|a:&Alert|match &a.source {
            AlertSource::Internal=>!self.fullscreen_hidden || a.health().is_none(),
            AlertSource::MailCode(..)=>!self.fullscreen_hidden,
            AlertSource::Messenger(client)=>client.enabled(&self.settings),
            AlertSource::External(id)=>self.settings.read_notifications && crate::messenger::NotificationFilter::for_settings(&self.settings).allows(id) && self.settings.notifications && !crate::messenger::suppresses_toast(&a.title,id,crate::messenger::toast_suppression(&self.settings)) && self.notification_apps.items.iter().any(|(key,_,on)|key==id && *on),
            #[cfg(windows)]
            AlertSource::Plugin { .. } => self.settings.notifications,
        };
        self.alerts.retain(&allowed);
        if self.notice.as_ref().is_some_and(|a|!allowed(a)){self.notice=None;}
        if self.hud_notice.as_ref().is_some_and(|a|!allowed(a)){self.hud_notice=None;}
        if self.fullscreen_hidden {
            self.pending.retain(|cmd|!matches!(cmd,Cmd::Notify(title,..)if HealthReminder::ALL.into_iter().any(|kind|title==kind.title())));
        }
        self.redact_notification_previews();
        if self
            .notice
            .as_ref()
            .is_some_and(|a| self.t - a.at > a.duration)
        {
            self.notice = None;
        }
        if !self.notification_center.dnd && self.notice.is_none() {
            if let Some(mut a) = self.alerts.pop_front() {
                a.at = self.t;
                self.notice = Some(a);
            }
        }
    }
    pub(crate) fn draw_notice(&mut self, c:&Card,panel:Rect,a:&Alert,_cmds:&mut Vec<Cmd>){
        let nc=c.clipped(0.0,0.0,panel.width(),panel.height());
        #[cfg(windows)]
        if let AlertSource::Plugin { source, id } = &a.source {
            self.draw_plugin_notice_banner(&nc, a, source, id, _cmds);
            return;
        }
        if let AlertSource::MailCode(account,uid)=&a.source {
            if let Some(item)=self.mail.alert_code_item(account,*uid,self.t,self.settings.mail_code_hide_seconds) {
                let code=item.code.as_deref().unwrap_or_default();
                let width=nc.text_w(code,27.0,W::Bold);
                let size=27.0*(126.0/width).min(1.0);
                crate::paint::bell(&nc,22.0,30.0,theme::GRAY,0.0);
                nc.centered_text(135.0,16.0,&nc.fit(&item.from,11.0,W::Regular,126.0),11.0,W::Regular,theme::GRAY,H::Center);
                nc.centered_text(135.0,39.0,code,size,W::Bold,theme::GREEN,H::Center);
                let copy_id=format!("mail-code-copy:{account}:{uid}");
                if notice_button(&nc,204.0,20.0,52.0,crate::tr!("复制", "Copy"),&copy_id) {
                    let code=code.to_owned();
                    self.notice=None;
                    self.code_copied(&code);
                    _cmds.push(Cmd::Copy(code));
                }
            }
            return;
        }
        if self.notification_code_ready(a.notice_id) {
            crate::paint::bell(&nc,22.0,22.0,theme::GRAY,0.0);
            nc.centered_text(44.0,14.0,&nc.fit(a.display_title(),11.0,W::Semibold,148.0),11.0,W::Semibold,theme::WHITE,H::Left);
            nc.centered_text(44.0,30.0,crate::tr!("收到验证码 · 点击复制", "Code received · Click to copy"),10.0,W::Regular,theme::GRAY,H::Left);
            let copy_id=format!("notification-code-copy:{}",a.notice_id);
            if notice_button(&nc,198.0,12.0,74.0,crate::tr!("复制验证码", "Copy code"),&copy_id) {self.copy_notification_code(a.notice_id,_cmds);}
            if notice_button(&nc,280.0,12.0,41.0,crate::tr!("关闭", "Close"),"notification-code-dismiss") {self.notice=None;self.notification_bell_until=0.0;}
            return;
        }
        if let Some(source)=a.messenger(){
            messenger_icon(&nc,22.0,22.0,source);
            nc.circle(31.0,14.0,2.6,Color32::from_rgb(255,72,72));
            nc.centered_text(44.0,14.0,a.display_title(),11.0,W::Semibold,theme::WHITE,H::Left);
            nc.centered_text(44.0,30.0,&nc.fit(&a.display_body(),10.5,W::Regular,154.0),10.5,W::Regular,theme::GRAY,H::Left);
            if notice_button(&nc,206.0,12.0,52.0,crate::tr!("查看", "View"),"messenger-view"){_cmds.push(Cmd::ViewMessenger(a.unread.unwrap_or_else(||self.latest_unread(source))));}
            if notice_button(&nc,265.0,12.0,52.0,crate::tr!("关闭", "Dismiss"),"messenger-dismiss"){
                if source.adapter().dismiss_unread{if let Some(unread)=a.unread{self.discard_unread(unread);}}
                self.notice=None;self.notification_bell_until=0.0;
            }
            return;
        }
        if a.source!=AlertSource::Internal {
            crate::paint::bell(&nc,310.0,22.0,theme::GRAY,crate::paint::bell_swing(self.t-a.at));
            nc.circle(314.0,17.5,2.0,Color32::from_rgb(255,72,72));
            nc.centered_text(16.0,14.0,&nc.fit(&a.title,11.0,W::Semibold,198.0),11.0,W::Semibold,theme::WHITE,H::Left);
            nc.centered_text(16.0,30.0,&nc.fit(&a.body,10.5,W::Regular,198.0),10.5,W::Regular,theme::GRAY,H::Left);
            if notice_button(&nc,226.0,12.0,60.0,crate::tr!("关闭", "Dismiss"),"external-dismiss"){
                self.notice=None;
                self.notification_bell_until=0.0;
            }
            return;
        }
        if let Some((meeting,_))=&a.meeting {
            let secondary=Color32::from_gray(174);
            notice_icon(&nc.scaled(34.0,46.0,36.0/28.0),34.0,46.0,a);
            let now=chrono::Local::now();
            let start=chrono::DateTime::from_timestamp(meeting.start,0).unwrap().with_timezone(&chrono::Local);
            let left=meeting.start-now.timestamp();
            let countdown=if left>0 {crate::tr!("{} 分钟后", "In {} min";(left+59)/60)}else{crate::tr!("正在开始", "Starting").into()};
            let countdown_width=nc.text_w(&countdown,10.5,W::Semibold)+16.0;
            let countdown_x=344.0-countdown_width;
            nc.centered_text(64.0,33.0,&start.format("%H:%M").to_string(),30.0,W::Semibold,theme::WHITE,H::Left);
            nc.fill(countdown_x,23.0,countdown_width,20.0,10.0,Color32::from_gray(28));
            nc.centered_text(countdown_x+countdown_width/2.0,33.0,&countdown,10.5,W::Semibold,theme::WHITE,H::Center);
            let overflow=(nc.text_w(&meeting.title,size::TITLE,W::Semibold)-280.0).max(0.0);
            let offset=(((self.t-a.at-1.2).max(0.0) as f32)*24.0).min(overflow);
            nc.clipped(64.0,52.0,280.0,24.0).centered_text(64.0-offset,64.0,&meeting.title,size::TITLE,W::Semibold,theme::WHITE,H::Left);
            nc.seg((16.0,84.0),(344.0,84.0),0.6,Color32::from_gray(36));
            let date=format!("{}{}",if start.date_naive()==now.date_naive(){crate::tr!("今天 · ", "Today · ")}else{""},start.format(crate::tr!("%-m月%-d日", "%b %-d")));
            nc.centered_text(16.0,110.0,&date,11.0,W::Regular,secondary,H::Left);
            let (dismiss,dc)=crate::paint::capsule(&nc,188.0,98.0,72.0,24.0,"meeting-dismiss",Color32::from_gray(32),Color32::from_gray(48));
            dc.centered_text(224.0,110.0,crate::tr!("关闭", "Dismiss"),10.5,W::Semibold,theme::WHITE,H::Center);
            if dismiss.on_hover_text(crate::tr!("关闭本次提醒，日程仍保留", "Dismiss this alert and keep the event")).clicked(){
                self.notice=None;
                return;
            }
            let (button,bc)=crate::paint::capsule(&nc,272.0,98.0,72.0,24.0,"meeting-action",Color32::from_gray(42),Color32::from_gray(56));
            bc.centered_text(308.0,110.0,crate::tr!("查看", "View"),10.5,W::Semibold,theme::WHITE,H::Center);
            if button.clicked() {
                self.notice=None;
                self.open_calendar(Some(meeting.clone()));
            }
            return;
        }
        if a.is_hud(){
            if a.title=="蓝牙设备" {
                let (name,status,battery)=bluetooth_notice_content(&a.body);
                let badge=if status=="已连接"{Color32::from_rgb(10,132,255)}else if let Some(level)=battery.filter(|_|status!="已断开"){crate::bluetooth_ui::level_color(level)}else{Color32::from_gray(95)};
                nc.circle(26.0,24.0,14.0,badge);
                let kind=a.bluetooth.map(|(kind,_)|kind).unwrap_or(crate::bt::DeviceKind::Other);
                device_icon(&nc,kind,17.0,15.0,18.0);
                let right=HUD_W-14.0;
                let name_end=if let Some(level)=battery {
                    let pct=format!("{level}%");
                    let pct_width=nc.text_w(&pct,10.5,W::Semibold);
                    let x=right-pct_width-22.0;
                    nc.stroke(x,20.0,15.0,8.0,2.0,1.0,Color32::from_gray(175));
                    nc.fill(x+15.5,22.5,2.0,3.0,0.8,Color32::from_gray(175));
                    let fill=11.0*level as f32/100.0;
                    if fill>0.0 {nc.fill(x+2.0,22.0,fill,4.0,1.0,crate::bluetooth_ui::level_color(level));}
                    nc.centered_text(right,24.0,&pct,10.5,W::Semibold,theme::WHITE,H::Right);
                    x-8.0
                } else {right};
                let name=if a.body=="已断开连接"{a.display_title()}else{name};
                nc.centered_text(49.0,16.0,&nc.fit(name,11.0,W::Semibold,(name_end-49.0).max(20.0)),11.0,W::Semibold,theme::WHITE,H::Left);
                nc.centered_text(49.0,32.0,&nc.fit(bluetooth_hud_status(status),10.5,W::Regular,right-49.0),10.5,W::Regular,theme::GRAY,H::Left);
                return;
            }
            match a.title.as_str(){
                "系统音量"=>{
                    nc.poly(&[(17.0,16.0),(21.0,16.0),(26.0,12.0),(26.0,26.0),(21.0,22.0),(17.0,22.0)],theme::WHITE);
                    if self.volume_ui.is_some_and(|(_,muted)|muted){nc.seg((29.0,16.0),(34.0,22.0),1.4,theme::WHITE);nc.seg((34.0,16.0),(29.0,22.0),1.4,theme::WHITE);}
                    else{nc.arc(26.0,19.0,5.0,-0.8,0.8,1.5,theme::WHITE);nc.arc(26.0,19.0,8.0,-0.7,0.7,1.3,theme::WHITE);}
                },
                _=>notice_icon(&nc,24.0,19.0,a),
            }
            if a.title=="系统音量" {
                self.draw_volume_hud(&nc);
            } else {
                let body_display=a.display_body();
                let (title,body)=if a.title=="键盘输入语言"{(crate::tr!("输入语言", "Input Language"),body_display.as_ref())}
                    else if a.title=="已切换电池供电"{(crate::tr!("电池供电", "On Battery"),body_display.as_ref())}
                    else if a.title=="网络连接"{
                        let (kind,status)=a.body.split_once(" · ").unwrap_or(("网络",a.body.as_str()));
                        (network_hud_text(kind),network_hud_text(status))
                    }
                    else{(a.display_title(),body_display.as_ref())};
                nc.centered_text(48.0,19.0,&nc.fit(title,11.0,W::Semibold,90.0),11.0,W::Semibold,theme::WHITE,H::Left);
                nc.centered_text(HUD_W-16.0,19.0,&nc.fit(body,10.5,W::Regular,92.0),10.5,W::Regular,if a.title=="大写锁定"&&a.body=="已开启"||a.title=="网络连接"&&a.body.contains("已连接"){theme::GREEN}else{theme::GRAY},H::Right);
            }
        } else {
            let is_sit=a.health()==Some(HealthReminder::Sit);let is_water=a.health()==Some(HealthReminder::Water);let is_focus=a.page==1;let is_power=a.title=="电量偏低";
            notice_icon(&nc,22.0,22.0,a);
            let max=if is_water||is_sit{125.0}else{195.0};
            nc.centered_text(43.0,14.0,&nc.fit(a.display_title(),11.0,W::Semibold,max),11.0,W::Semibold,theme::WHITE,H::Left);
            nc.centered_text(43.0,30.0,&nc.fit(&a.display_body(),10.5,W::Regular,max),10.5,W::Regular,theme::GRAY,H::Left);
            if is_sit {
                if notice_button(&nc,181.0,12.0,62.0,crate::tr!("知道了", "Got it"),"sit-confirm-read"){self.confirm_health_reminder(HealthReminder::Sit);}
                if notice_button(&nc,250.0,12.0,68.0,crate::tr!("起身了", "Stood Up"),"sit-confirm"){self.notice=None;self.stood_up();}
            }else if is_water {
                if notice_button(&nc,181.0,12.0,62.0,crate::tr!("知道了", "Got it"),"water-confirm-read"){self.confirm_health_reminder(HealthReminder::Water);}
                if notice_button(&nc,250.0,12.0,68.0,crate::tr!("喝一口", "Log Drink"),"water-confirm"){self.notice=None;self.drink_water();}
            }else{
                let label=if is_focus{crate::tr!("开始", "Start")}else if is_power{crate::tr!("知道了", "Got it")}else{crate::tr!("查看", "View")};
                if notice_button(&nc,257.0,12.0,60.0,label,"notice-action"){
                    self.notice=None;if is_power{return;}if is_focus{self.pomo.running=true;}else if a.page<6{
                        self.show_page(a.page);
                        if a.page==4 {
                            let order=self.todos.display_order(&self.today);
                            if let Some(index)=order.iter().position(|&i|self.todos.items[i].text==a.body && !self.todos.items[i].done_for(&self.today)){
                                self.todo_first=index.min(order.len().saturating_sub(3));
                            }
                        }
                    }else{self.settings_tab=6;self.open_settings();}
                }
            }
            if let Some(kind)=a.health() {
                if nc.hit(0.0,0.0,175.0,44.0,"health-notice-confirm").clicked(){self.confirm_health_reminder(kind);}
            }
        }
    }
    /// v0.5.4：可交互音量条。样式参考 oyenza-studio（MIT）的 HUD 音量条：
    /// 圆角胶囊、填充缓动、拖动时加粗并出现手柄；拖动/滚轮改音量，点喇叭静音。
    pub(crate) fn draw_volume_hud(&mut self, nc: &Card) {
        let (v, muted) = self.volume_ui.unwrap_or((0, false));
        let v = v.min(100);
        // 喇叭：点击静音 / 恢复
        let icon = nc.hit(12.0, 9.0, 28.0, 22.0, "volume-mute");
        if icon.clicked() && nc.live {
            self.volume_ui = Some((v, !muted));
            self.volume_quiet_until = self.t + 0.9;
            self.pending.push(Cmd::ToggleMute);
        }
        // 滑条：拖动 / 点击定位；滚轮微调
        let track = nc.hit_drag(HUD_TRACK_X, 8.0, HUD_TRACK_W, 24.0, "volume-track");
        let mut want: Option<u32> = None;
        if track.dragged() || track.clicked() {
            if let Some(p) = track.interact_pointer_pos() {
                let x = nc.to_local(p).x;
                want = Some((((x - HUD_TRACK_X) / HUD_TRACK_W) * 100.0).clamp(0.0, 100.0).round() as u32);
            }
        } else if nc.live && track.hovered() {
            let dy = nc.ui.ctx().input(|i| i.raw_scroll_delta.y);
            if dy.abs() > 0.5 {
                want = Some(((v as f32 + (dy / 120.0) * 4.0).clamp(0.0, 100.0)).round() as u32);
            }
        }
        if let Some(nv) = want {
            if self.volume_ui.map(|(o, _)| o) != Some(nv) || muted {
                self.volume_ui = Some((nv, false));
                self.volume_quiet_until = self.t + 0.9;
                self.pending.push(Cmd::SetVolume(nv));
            }
        }
        let (v, muted) = self.volume_ui.unwrap_or((v, muted));
        let pressed = track.dragged() || track.is_pointer_button_down_on() || icon.is_pointer_button_down_on();
        let target = if muted { 0.0 } else { v as f32 / 100.0 };
        self.volume_a = crate::anim::approach(self.volume_a, target, if pressed { 34.0 } else { 13.0 }, self.dt);
        let h = if pressed { 7.0 } else { 5.0 };
        let y = 19.0 - h / 2.0;
        nc.fill(HUD_TRACK_X, y, HUD_TRACK_W, h, h / 2.0, Color32::from_white_alpha(if pressed { 46 } else { 34 }));
        if self.volume_a > 0.0 {
            let w = (HUD_TRACK_W * self.volume_a).max(h);
            let col = if muted { Color32::from_gray(150) } else { theme::WHITE };
            nc.fill(HUD_TRACK_X, y, w, h, h / 2.0, col);
            nc.fill(HUD_TRACK_X, y + 0.8, (w - 1.2).max(0.0), h * 0.4, h * 0.2, Color32::from_white_alpha(64));
            if pressed {
                nc.circle(HUD_TRACK_X + w - h / 2.0, y + h / 2.0, h * 0.95, col);
            }
        }
        let label = if muted { crate::tr!("静音", "Muted").to_string() } else { format!("{v}%") };
        nc.centered_text(HUD_W - 26.0, 19.0, &label, 10.5, if pressed { W::Semibold } else { W::Regular }, if muted { theme::GRAY } else { theme::WHITE }, H::Center);
    }

    pub(crate) fn drink_water(&mut self) {        let hour = self.current_hour;
        let amount = self.settings.serving_ml;
        let was = self.water.percent();
        let before = self.water.drunk_ml;
        self.water.drink(amount, hour);
        let amount = self.water.drunk_ml.saturating_sub(before);
        self.last_drink = Some((amount, hour));
        self.confirm_health_reminder(HealthReminder::Water);
        self.pet.react(PetState::Satisfied);
        self.say(crate::tr!("已记录 {amount} ml", "Logged {amount} mL";));
        if was < 100.0 && self.water.percent() >= 100.0 {
            self.alert("今日饮水目标达成", crate::tr!("做得不错，继续保持", "Good work!"), 2, true);
        }
    }


}

/// 将本地提醒时间规范化，拒绝不存在的日期与超出范围的时分。
pub(crate) fn parse_due(value: &str, today: &str) -> Option<String> {
    let value = value.trim();
    let full = if value.len() == 5 {
        format!("{today} {value}")
    } else {
        value.to_string()
    };
    if !full.is_ascii() || full.len() != 16 {
        return None;
    }
    let b = full.as_bytes();
    if b[4] != b'-' || b[7] != b'-' || b[10] != b' ' || b[13] != b':' {
        return None;
    }
    let year = full[0..4].parse::<u32>().ok()?;
    let month = full[5..7].parse::<usize>().ok()?;
    let day = full[8..10].parse::<u32>().ok()?;
    let hour = full[11..13].parse::<u32>().ok()?;
    let minute = full[14..16].parse::<u32>().ok()?;
    if !(2000..=9999).contains(&year) || !(1..=12).contains(&month) || hour > 23 || minute > 59 {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if day == 0 || day > days[month - 1] {
        return None;
    }
    Some(full)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn island_size_drag_commits_only_on_release(){
        let ctx=egui::Context::default();let mut value=100;
        let pos=egui::pos2(30.0,30.0);let end=egui::pos2(110.0,30.0);
        let button=|pos,pressed|egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()};
        let frames=[vec![],vec![egui::Event::PointerMoved(pos)],vec![button(pos,true)],vec![egui::Event::PointerMoved(end)],vec![button(end,false)]];
        for (i,events) in frames.into_iter().enumerate(){
            let _=ctx.run(egui::RawInput{events,screen_rect:Some(Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(320.0,80.0))),..Default::default()},|ctx|{
                egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(20)).show(ctx,|ui|{ui.spacing_mut().slider_width=180.0;island_size_slider(ui,&mut value);});
            });
            if i<4{assert_eq!(value,100);}else{assert_ne!(value,100);}
        }
    }
    #[test]
    fn number_stepper_clicks_follow_steps_and_limits() {
        for (initial,step,x,expected) in [(5u32,1,127.0,6),(5,1,13.0,4),(0,1,13.0,0),(10,1,127.0,10),(9,3,127.0,10),(1,3,13.0,0)] {
            let ctx=egui::Context::default();
            let mut value=initial;
            let pos=egui::pos2(x+20.0,34.0);
            let events=[vec![],vec![egui::Event::PointerMoved(pos)],vec![egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed:true,modifiers:Default::default()}],vec![egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed:false,modifiers:Default::default()}]];
            for events in events {
                let raw=egui::RawInput{screen_rect:Some(Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(200.0,80.0))),events,..Default::default()};
                let _=ctx.run(raw,|ctx|{
                    egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(20)).show(ctx,|ui|{
                        ui.horizontal(|ui|{number_stepper(ui,&mut value,0,10,"",step,76.0);});
                    });
                });
            }
            assert_eq!(value,expected,"初值 {initial}，步长 {step}，点击位置 {x}");
        }
    }

    #[test]
    fn number_stepper_fits_with_settings_button_padding() {
        let ctx=egui::Context::default();
        let raw=egui::RawInput{screen_rect:Some(Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(340.0,240.0))),..Default::default()};
        let _=ctx.run(raw,|ctx|{
            egui::CentralPanel::default().frame(egui::Frame::new()).show(ctx,|ui|{
                ui.spacing_mut().button_padding=egui::vec2(10.0,6.0);
                for mut value in [0u32,25,180] {
                    let row=ui.horizontal(|ui|{number_stepper(ui,&mut value,0,180," 分钟",1,76.0);});
                    assert!(row.response.rect.width()<=140.1,"数值控件超出预留宽度：{}",row.response.rect.width());
                }
                for mut value in [25u32,5,15] {setting_number(ui,"计时时长",&mut value,1,180," 分钟",1.0);}
                assert!(ui.min_rect().right()<=340.1,"连续数值行不应撑宽卡片");
            });
        });
    }

    #[test]
    fn settings_groups_keep_every_page_reachable() {
        let groups = ["通用", "音乐", "", "", "待办与置物", "待办与置物", "消息提醒", "邮箱", "日程", "关于", "页面管理", "AI 额度", "天气", "外观", "位置", "系统性能", "无线设备"];
        for (tab, expected) in groups.iter().enumerate() {
            if matches!(tab,2|3) { continue; }
            let groups = settings_groups();
            let matches: Vec<_> = groups.iter().filter(|(_,start,end,_)| (*start..=*end).contains(&tab)).collect();
            assert_eq!(matches.len(), 1, "页面 {tab} 必须且只能属于一个分组");
            assert_eq!(matches[0].0, *expected);
        }
    }

    #[test]
    fn bluetooth_notice_uses_real_connection_and_battery_data(){
        assert_eq!(bluetooth_notice_content("OpenMove by Shokz · 电量 80%"),("OpenMove by Shokz","已连接",Some(80)));
        assert_eq!(bluetooth_notice_content("耳机"),("耳机","已连接",None));
        assert_eq!(bluetooth_notice_content("已断开连接"),("蓝牙设备","已断开",None));
        assert_eq!(bluetooth_notice_content("青龙键盘 · 已断开"),("青龙键盘","已断开",None));
        assert_eq!(bluetooth_notice_content("耳机 · 电量 101%"),("耳机 · 电量 101%","已连接",None));
    }

    #[test]
    fn device_icons_render_as_visible_svg() {
        for kind in ALL_DEVICE_KINDS {
            let egui::ImageSource::Bytes{bytes,..}=device_icon_source(kind) else {panic!("{kind:?}")};
            let image=egui_extras::image::load_svg_bytes(&bytes).unwrap();
            assert!(image.pixels.iter().any(|p|p.a()>0),"{kind:?}");
        }
    }

    /// 图标要在圆环里视觉居中：按 96px 渲染后，不透明部分的外框中心偏离不超过 0.25 个图标单位。
    #[test]
    fn device_icons_are_visually_centered() {
        let mut off=vec![];
        for kind in ALL_DEVICE_KINDS {
            let egui::ImageSource::Bytes{uri,bytes}=device_icon_source(kind) else {panic!()};
            let image=egui_extras::image::load_svg_bytes_with_size(&bytes,Some(egui::load::SizeHint::Size(96,96))).unwrap();
            let [w,h]=image.size;let (mut x0,mut y0,mut x1,mut y1)=(w,h,0,0);
            for y in 0..h {for x in 0..w {if image.pixels[y*w+x].a()>40 {x0=x0.min(x);y0=y0.min(y);x1=x1.max(x);y1=y1.max(y);}}}
            let dx=(w as f32/2.0-(x0+x1+1) as f32/2.0)*24.0/w as f32;let dy=(h as f32/2.0-(y0+y1+1) as f32/2.0)*24.0/h as f32;
            println!("ICON-OFFSET {uri} {dx:.2} {dy:.2}");
            if dx.abs()>0.25||dy.abs()>0.25 {off.push(format!("{kind:?} 偏移 ({dx:.2},{dy:.2})"));}
        }
        assert!(off.is_empty(),"图标没有居中：{off:?}");
    }

    #[test]
    fn due_time_checks_calendar_and_format() {
        assert_eq!(
            parse_due("09:30", "2026-10-29").as_deref(),
            Some("2026-10-29 09:30")
        );
        assert!(parse_due("2026-02-29 12:00", "").is_none());
        assert!(parse_due("2028-02-29 12:00", "").is_some());
        for value in [
            "24:00",
            "12:60",
            "明天中午",
            "2026-13-01 10:00",
            "2026-00-01 10:00",
        ] {
            assert!(parse_due(value, "2026-10-29").is_none());
        }
    }
}

pub(crate) struct TaskDraft {index:usize,original:String,text:String,due:String,error:String,focused:bool,reminder_only:bool,pub(crate) repeat:u8,pub(crate) picker:crate::task_picker::ReminderPicker}
impl App {
    pub(crate) fn open_task_dialog(&mut self,index:usize){
        self.todo_choosing=false;
        if let Some(task)=self.todos.items.get(index){
            let draft=TaskDraft{index,original:task.text.clone(),text:task.text.clone(),due:task.due.clone().unwrap_or_default(),error:String::new(),focused:false,reminder_only:false,repeat:task.repeat,picker:crate::task_picker::ReminderPicker::new(task.due.as_deref())};
            self.show_page(4);self.task_dialog=Some(draft);
        }
    }
    pub(crate) fn open_task_reminder(&mut self,index:usize){
        self.open_task_dialog(index);
        if let Some(d)=self.task_dialog.as_mut(){d.reminder_only=true;d.picker.show();}
    }
    pub(crate) fn draw_task_editor(&mut self,c:&Card){
        if self.task_dialog.as_ref().is_some_and(|draft|draft.picker.open){self.draw_task_reminder(c);return;}
        let reminder_only=self.task_dialog.as_ref().is_some_and(|d|d.reminder_only);
        c.text(15.0,25.0,if reminder_only{crate::tr!("设置提醒", "Set Reminder")}else{crate::tr!("编辑待办", "Edit Task")},size::TITLE,W::Bold,theme::WHITE,H::Left);
        c.text(43.0,48.0,if reminder_only{crate::tr!("待办", "Task")}else{crate::tr!("内容", "Task")},10.5,W::Regular,theme::GRAY,H::Left);
        c.fill(91.0,33.0,275.0,20.0,6.0,theme::CARD);
        if let Some(d)=self.task_dialog.as_ref().filter(|d|d.reminder_only){
            c.text(97.0,47.0,&c.fit(&d.text,11.5,W::Regular,260.0),11.5,W::Regular,theme::WHITE,H::Left);
        }
        c.text(43.0,72.0,crate::tr!("提醒", "Alert"),10.5,W::Regular,theme::GRAY,H::Left);
        let time=self.task_dialog.as_ref().map(|d|if d.due.is_empty(){crate::tr!("点击选择时间", "Choose a time").into()}
            else if d.repeat!=0{format!("{} {}",crate::model::repeat_label(d.repeat),d.due.get(11..16).unwrap_or(&d.due))}else{d.due.clone()}).unwrap_or_default();
        if setting_button(c,91.0,58.0,275.0,&time,false,"task-select-reminder"){if let Some(d)=self.task_dialog.as_mut(){d.picker.show();}}
        // 每周重复：七个星期按钮，全不选即一次性待办。
        c.text(43.0,95.0,crate::tr!("重复", "Repeat"),10.5,W::Regular,theme::GRAY,H::Left);
        self.task_repeat_chips(c,91.0,81.0,25.0,19.0,28.0);
        let repeat=self.task_dialog.as_ref().map(|d|d.repeat).unwrap_or(0);
        let quick=if repeat==crate::model::REPEAT_ALL{crate::tr!("不重复", "No Repeat")}else{crate::tr!("每天", "Daily")};
        if setting_button(c,289.0,81.0,77.0,quick,false,"task-repeat-all"){
            if let Some(d)=self.task_dialog.as_mut(){d.repeat=if d.repeat==crate::model::REPEAT_ALL{0}else{crate::model::REPEAT_ALL};}
        }
        if let Some(d)=&self.task_dialog {
            let summary=if d.repeat!=0{crate::model::repeat_label(d.repeat)}else{crate::tr!("只做一次", "Once").into()};
            let hint=if d.error.is_empty(){summary.as_str()}else{&d.error};
            c.text(43.0,117.0,&c.fit(hint,10.5,W::Regular,if reminder_only{140.0}else{154.0}),10.5,if d.error.is_empty(){W::Regular}else{W::Semibold},if d.error.is_empty(){theme::GRAY}else{theme::RED},H::Left);
        }
        if reminder_only {
            let has_reminder=self.task_dialog.as_ref().and_then(|d|self.todos.items.get(d.index)).is_some_and(|task|task.due.is_some());
            let skip=if has_reminder{crate::tr!("取消提醒", "Clear Alert")}else if repeat!=0{crate::tr!("只设重复", "Repeat Only")}else{crate::tr!("暂不提醒", "Skip")};
            if setting_button(c,188.0,104.0,88.0,skip,false,"task-reminder-skip"){
                if let Some(d)=self.task_dialog.as_mut(){d.due.clear();}
                self.save_task_editor();
            }
        }else if setting_button(c,202.0,104.0,74.0,crate::tr!("取消", "Cancel"),false,"task-cancel"){self.task_dialog=None;}
        if setting_button(c,286.0,104.0,80.0,if reminder_only{crate::tr!("选择时间", "Pick Time")}else{crate::tr!("保存", "Save")},true,"task-save"){
            if reminder_only{if let Some(d)=self.task_dialog.as_mut(){d.picker.show();}}else{self.save_task_editor();}
        }
    }
    pub(crate) fn task_editor_inputs(&mut self,ui:&mut egui::Ui,origin:egui::Pos2,cmds:&mut Vec<Cmd>){
        let Some(d)=self.task_dialog.as_mut() else{return};
        if d.reminder_only || d.picker.open{return;}
        let name=ui.put(Rect::from_min_size(origin+egui::vec2(97.0,35.0),egui::vec2(260.0,17.0)),egui::TextEdit::singleline(&mut d.text).vertical_align(egui::Align::Center).id(egui::Id::new("task-name-edit")).frame(false).font(theme::font(11.5,W::Regular)));
        let first_focus=!d.focused;
        if first_focus{name.request_focus();d.focused=true;cmds.push(Cmd::Focus);}
        // 新建内容与下一步共用这一帧，避免同一次回车又提交了空提醒。
        if !first_focus && ui.input(|i|i.key_pressed(egui::Key::Enter)){self.save_task_editor();}
    }
    /// 七个星期按钮（一…日），点一下切换；全不选即一次性待办。
    fn task_repeat_chips(&mut self,c:&Card,x:f32,y:f32,w:f32,h:f32,step:f32){
        let repeat=self.task_dialog.as_ref().map(|d|d.repeat).unwrap_or(0);
        for (day,name) in crate::model::weekday_names().iter().enumerate() {
            let on=repeat&(1<<day)!=0;
            let cx=x+day as f32*step;
            let (r,b)=crate::paint::capsule(c,cx,y,w,h,&format!("task-repeat-{day}"),if on{Color32::from_rgb(39,94,150)}else{theme::BTN},theme::BTN_HOVER);
            b.centered_text(cx+w/2.0,y+h/2.0,name,if h<18.0{9.5}else{10.5},W::Semibold,if on{theme::WHITE}else{theme::GRAY},H::Center);
            if r.on_hover_text(crate::tr!("每周{name}", "Every {name}";)).clicked(){
                if let Some(d)=self.task_dialog.as_mut(){d.repeat^=1<<day;d.error.clear();}
            }
        }
    }
    fn draw_task_reminder(&mut self,c:&Card){
        use crate::task_picker::PickerAction;
        let Some(d)=self.task_dialog.as_mut().filter(|d|d.picker.open) else{return};
        let has_reminder=self.todos.items.get(d.index).is_some_and(|task|task.due.is_some());
        let title=crate::tr!("待办", "Task");
        let title_end=if crate::locale::is_english(){15.0+c.text_w(title,size::TITLE,W::Bold)+5.0}else{44.0};
        c.text(15.0,25.0,title,size::TITLE,W::Bold,theme::WHITE,H::Left);
        c.text(title_end,25.0,crate::tr!("清单", "List"),size::TITLE,W::Bold,theme::GREEN,H::Left);
        let (done,total)=self.todos.progress(&self.today);
        c.text(42.0,61.0,&format!("{done}/{total}"),29.0,W::Bold,theme::WHITE,H::Left);
        // 左侧：每周重复。选了星期几后，提醒只按时间、在这些日子到点提醒。
        d.picker.repeat_note=Some(if d.repeat!=0{crate::tr!("{} · 到点提醒", "{} · Alert at start";crate::model::repeat_label(d.repeat))}else{String::new()});
        let action=d.picker.draw(c,&d.text,has_reminder);
        let focus=std::mem::take(&mut d.picker.focus);
        let (chip_width,chip_step)=if crate::locale::is_english(){(24.0,26.5)}else{(17.0,19.5)};
        self.task_repeat_chips(c,41.0,84.0,chip_width,16.0,chip_step);
        let Some(d)=self.task_dialog.as_mut() else{return};
        if focus{self.pending.push(Cmd::Focus);}
        match action{
            Some(PickerAction::Save)=>{d.due=d.picker.due();d.picker.open=false;if d.reminder_only{self.save_task_editor();}},
            Some(PickerAction::Skip)=>{d.due.clear();d.picker.open=false;if d.reminder_only{self.save_task_editor();}},
            Some(PickerAction::Cancel)=>{d.picker.open=false;if d.reminder_only{self.task_dialog=None;}},
            None=>{},
        }
    }
    fn save_task_editor(&mut self){
        let Some(mut d)=self.task_dialog.take() else{return};
        let due=if d.due.trim().is_empty(){Some(None)}else{parse_due(&d.due,&self.today).map(Some)};
        if d.text.trim().is_empty(){d.error=crate::tr!("请填写任务内容", "Enter a task.").into();}
        else if due.is_none(){d.error=crate::tr!("时间格式应为 18:30 或完整日期时间", "Use 18:30 or a full date and time.").into();}
        else if self.todos.items.get(d.index).is_none_or(|t|t.text!=d.original){d.error=crate::tr!("任务已变化，请取消后重新打开", "This task changed. Close and reopen it.").into();}
        else{
            let item=&mut self.todos.items[d.index];
            if item.repeat!=d.repeat{item.done_on=None;}
            item.text=d.text.trim().into();item.due=due.unwrap();item.reminded=false;item.reminded_on=None;item.repeat=d.repeat;
            self.todos.save();self.say(crate::tr!("待办已保存", "Task saved"));return;
        }
        self.task_dialog=Some(d);
    }
}

fn notice_button(c:&Card,x:f32,y:f32,w:f32,text:&str,id:&str)->bool {
    let Some(c)=c.edge_control(x,y,w,20.0) else {return false};
    let (r,b)=crate::paint::capsule(&c,x,y,w,20.0,id,Color32::from_gray(35),theme::BTN_HOVER);
    b.centered_text(x+w/2.0,y+10.0,text,10.5,W::Semibold,theme::WHITE,H::Center);
    r.clicked()
}

fn setting_button(c:&Card,x:f32,y:f32,w:f32,text:&str,on:bool,id:&str)->bool {
    let (r,b)=crate::paint::capsule(c,x,y,w,19.0,id,if on{Color32::from_rgb(39,94,150)}else{theme::BTN},theme::BTN_HOVER);
    b.text(x+w/2.0,y+13.3,text,10.5,W::Semibold,theme::WHITE,H::Center);
    r.clicked()
}

fn switch(ui:&mut egui::Ui,value:&mut bool)->bool {
    let (rect,response)=ui.allocate_exact_size(egui::vec2(34.0,20.0),egui::Sense::click());
    if response.clicked(){*value=!*value;}
    let fill=if *value{Color32::from_rgb(48,184,92)}else{settings_color(&ui.ctx().clone(),Color32::from_rgb(82,82,87),Color32::from_rgb(203,207,214))};
    ui.painter().rect_filled(rect,10.0,fill);
    let x=if *value{rect.right()-10.0}else{rect.left()+10.0};
    ui.painter().circle_filled(egui::pos2(x,rect.center().y+0.5),7.5,Color32::from_black_alpha(35));
    ui.painter().circle_filled(egui::pos2(x,rect.center().y),7.0,Color32::WHITE);
    response.clicked()
}
/// 设置页版式：标签列宽、开关尺寸、控件与卡片右边缘之间的固定留白。
pub(crate) const SETTINGS_LABEL_W: f32 = 80.0;
pub(crate) const SETTINGS_SWITCH_W: f32 = 34.0;
const SETTINGS_ROW_GAP: f32 = 16.0;

fn setting_row_text(ui:&mut egui::Ui,title:&str,description:&str,width:f32){
    let ctx=&ui.ctx().clone();
    ui.vertical(|ui|{
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y=2.0;
        ui.add(egui::Label::new(egui::RichText::new(title).size(13.0).color(settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41)))).wrap());
        if !description.is_empty(){ui.add(egui::Label::new(egui::RichText::new(description).size(11.5).color(settings_color(ctx,Color32::from_gray(185),Color32::from_gray(82)))).wrap());}
    });
}

/// 开关行：左侧标题 + 说明（宽度固定、自动换行），右侧开关，长说明也不会把开关挤出卡片。
pub(crate) fn setting_row(ui:&mut egui::Ui,title:&str,description:&str,value:&mut bool){
    ui.add_space(2.0);
    ui.horizontal(|ui|{
        let text_w=(ui.available_width()-SETTINGS_SWITCH_W-SETTINGS_ROW_GAP).max(120.0);
        setting_row_text(ui,title,description,text_w);
        // add_space 之后还会再插入一次 item_spacing.x，这里一并扣掉，开关才不会每行往外挤一点。
        ui.add_space((ui.available_width()-SETTINGS_SWITCH_W-ui.spacing().item_spacing.x).max(0.0));
        switch(ui,value);
    });
    ui.add_space(2.0);
}

/// 模块关闭时禁用常驻开关，圆点仍反映保存的偏好。
fn resident_setting_row(ui:&mut egui::Ui,title:&str,description:&str,module_on:bool,value:&mut bool){
    ui.add_enabled_ui(module_on,|ui|{
        setting_row(ui,title,if module_on {description}else{crate::tr!("功能页已关闭", "This feature is off")},value);
    });
}

pub(crate) const PAGE_VISIBILITY_ACTION_WIDTH: f32 = 92.0;

pub(crate) fn page_visibility_action(ui:&mut egui::Ui,on:bool,hidden:bool,can_disable:bool)->bool{
    let label=if hidden {crate::tr!("显示入口", "Show")} else if on {crate::tr!("关闭并隐藏", "Off & Hide")} else {crate::tr!("隐藏入口", "Hide")};
    let response=ui.add_enabled_ui(can_disable,|ui|{
        ui.add_sized([PAGE_VISIBILITY_ACTION_WIDTH,26.0],egui::Button::new(egui::RichText::new(label).size(12.0)).frame(false))
    }).inner.on_disabled_hover_text(crate::tr!("至少保留一个页面", "Keep at least one page"));
    if response.clicked() {ui.ctx().request_repaint();}
    response.clicked()
}

/// 设置页统一的分段选择器（灰色底框 + 选中块）。返回值为是否发生了切换。
pub(crate) fn settings_segmented<T:PartialEq+Copy>(ui:&mut egui::Ui,value:&mut T,options:&[(T,&str)],item_w:f32)->bool{
    let ctx=&ui.ctx().clone();
    let mut changed=false;
    egui::Frame::new().fill(settings_color(ctx,Color32::from_rgb(28,28,30),Color32::from_rgb(230,233,238)))
        .corner_radius(8.0).inner_margin(3).show(ui,|ui|{
            ui.horizontal_wrapped(|ui|{
                ui.spacing_mut().item_spacing.x=2.0;
                for (option,label) in options {
                    let selected=*value==*option;
                    let text_color=if selected{settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41))}else{settings_color(ctx,Color32::from_gray(200),Color32::from_gray(70))};
                    let text=ui.painter().layout_no_wrap((*label).to_owned(),egui::FontId::proportional(12.0),text_color);
                    let button=egui::Button::new("")
                        .fill(if selected{settings_color(ctx,Color32::from_rgb(72,72,76),Color32::WHITE)}else{Color32::TRANSPARENT})
                        .stroke(egui::Stroke::NONE).corner_radius(6.0);
                    let width=item_w.max(text.size().x+20.0);
                    // 选中项浮起一点：浅色模式白底加淡阴影，深色模式更亮的底色加阴影。
                    let response=if selected {
                        egui::Frame::new().corner_radius(6.0).shadow(egui::Shadow{offset:[0,1],blur:4,spread:0,color:Color32::from_black_alpha(if ui.visuals().dark_mode{90}else{38})})
                            .show(ui,|ui|ui.add_sized([width,26.0],button)).inner
                    } else {ui.add_sized([width,26.0],button)};
                    response.widget_info(||egui::WidgetInfo::selected(egui::WidgetType::Button,ui.is_enabled(),selected,*label));
                    // 混排时数字与汉字的字形高度不同，用可见字形中心对齐控件。
                    let center=response.rect.center();
                    let origin=egui::pos2(center.x-text.size().x/2.0,center.y-text.mesh_bounds.center().y);
                    ui.painter().galley(origin,text,text_color);
                    if response.clicked() && !selected {*value=*option;changed=true;}
                }
            });
        });
    changed
}

/// 选项行：标签列之后紧跟控件，同一卡片里所有控件左缘对齐成一条竖线。
pub(crate) fn settings_control_row_right(ui:&mut egui::Ui,title:&str,controls:impl FnOnce(&mut egui::Ui))->egui::Response{
    settings_control_row(ui,title,SETTINGS_LABEL_W,|ui|ui.horizontal(|ui|controls(ui)).response)
}

/// 设置项下方的说明文字。
fn island_size_slider(ui:&mut egui::Ui,value:&mut u32)->egui::Response {
    let id=ui.make_persistent_id("island-size-draft");
    let mut draft=ui.data(|d|d.get_temp::<u32>(id)).unwrap_or(*value);
    let response=ui.add(egui::Slider::new(&mut draft,crate::model::ISLAND_SIZE_MIN..=crate::model::ISLAND_SIZE_MAX)
        .step_by(crate::model::ISLAND_SIZE_STEP as f64).suffix("%"));
    if ui.input(|i|i.pointer.primary_down()) {
        if response.changed(){ui.data_mut(|d|d.insert_temp(id,draft));}
    }else{
        *value=crate::model::island_size_value(draft);
        ui.data_mut(|d|d.remove::<u32>(id));
    }
    response
}

pub(crate) fn settings_hint(ui:&mut egui::Ui,text:&str){
    let ctx=&ui.ctx().clone();
    ui.add(egui::Label::new(egui::RichText::new(text).size(11.5).color(settings_color(ctx,Color32::from_gray(170),Color32::from_gray(92)))).wrap());
}
pub(crate) fn settings_card(ui:&mut egui::Ui,add:impl FnOnce(&mut egui::Ui)) {
    let ctx=&ui.ctx().clone();
    egui::Frame::new().fill(settings_color(ctx,Color32::from_rgb(35,35,38),Color32::from_rgb(255,255,255)))
        .corner_radius(10.0).inner_margin(egui::Margin::symmetric(16,12))
        .show(ui,|ui|{ui.set_min_width(ui.available_width());ui.spacing_mut().item_spacing.y=8.0;add(ui);});
}

/// 卡片底部的「高级」折叠区：只放内容多的页面里不常改的项，默认收起。整条都可以点，右侧箭头表示展开状态。
pub(crate) fn settings_advanced(ui:&mut egui::Ui,id:&str,add:impl FnOnce(&mut egui::Ui)){
    let ctx=&ui.ctx().clone();
    let state=egui::Id::new(("settings-advanced",id));
    let mut open=ctx.data(|d|d.get_temp::<bool>(state)).unwrap_or(false);
    ui.add_space(2.0);
    let (rect,response)=ui.allocate_exact_size(egui::vec2(ui.available_width(),34.0),egui::Sense::click());
    if response.hovered(){ui.painter().rect_filled(rect.expand2(egui::vec2(6.0,0.0)),7.0,settings_color(ctx,Color32::from_rgb(44,44,48),Color32::from_rgb(242,244,247)));}
    let fg=settings_color(ctx,Color32::from_gray(205),Color32::from_gray(60));
    ui.painter().text(egui::pos2(rect.left(),rect.center().y),egui::Align2::LEFT_CENTER,crate::tr!("高级", "Advanced"),egui::FontId::proportional(13.0),fg);
    // 右侧箭头：收起朝右，展开朝下。
    let c=egui::pos2(rect.right()-10.0,rect.center().y);
    let pts=if open{vec![c+egui::vec2(-4.5,-2.0),c+egui::vec2(0.0,2.5),c+egui::vec2(4.5,-2.0)]}else{vec![c+egui::vec2(-2.0,-4.5),c+egui::vec2(2.5,0.0),c+egui::vec2(-2.0,4.5)]};
    ui.painter().add(egui::Shape::line(pts,egui::Stroke::new(1.6,fg)));
    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked(){open=!open;ctx.data_mut(|d|d.insert_temp(state,open));}
    if open {
        ui.spacing_mut().item_spacing.y=8.0;
        add(ui);
    }
}
/// 状态小标签：「已开启」绿色，「已关闭」灰色；固定高度的胶囊，不随行高拉伸。
fn settings_state_chip(ui:&mut egui::Ui,on:bool){
    let ctx=&ui.ctx().clone();
    let (text,fg,bg)=if on{(crate::tr!("已开启", "On"),settings_color(ctx,Color32::from_rgb(127,214,155),Color32::from_rgb(29,122,60)),settings_color(ctx,Color32::from_rgb(28,51,36),Color32::from_rgb(227,244,232)))}
        else{(crate::tr!("已关闭", "Off"),settings_color(ctx,Color32::from_gray(160),Color32::from_gray(105)),settings_color(ctx,Color32::from_rgb(44,44,48),Color32::from_rgb(232,235,240)))};
    let galley=ui.painter().layout_no_wrap(text.into(),egui::FontId::proportional(11.5),fg);
    let (rect,_)=ui.allocate_exact_size(egui::vec2(galley.size().x+16.0,20.0),egui::Sense::hover());
    ui.painter().rect_filled(rect,10.0,bg);
    ui.painter().galley(rect.center()-galley.size()/2.0,galley,fg);
}
/// 设置页统一的控件样式（按钮、输入框、选中色）；设置页正文和弹窗共用。
pub(crate) fn settings_apply_style(ui:&mut egui::Ui){
    let ctx=&ui.ctx().clone();
    // 分割线：浅色模式用很淡的灰，深色模式略亮于卡片，不再是系统默认的粗灰线。
    ui.visuals_mut().widgets.noninteractive.bg_stroke=egui::Stroke::new(1.0,settings_color(ctx,Color32::from_rgb(52,52,57),Color32::from_rgb(233,235,240)));
    ui.spacing_mut().item_spacing.y=ui.spacing().item_spacing.y.max(5.0);
    ui.spacing_mut().item_spacing=egui::vec2(8.0,5.0);
    ui.spacing_mut().button_padding=egui::vec2(10.0,6.0);
    ui.style_mut().text_styles.insert(egui::TextStyle::Small,egui::FontId::proportional(12.0));
    ui.visuals_mut().override_text_color=Some(settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41)));
    ui.visuals_mut().extreme_bg_color=settings_color(ctx,Color32::from_rgb(25,25,28),Color32::from_rgb(244,246,249));
    ui.visuals_mut().widgets.inactive.bg_fill=settings_color(ctx,Color32::from_rgb(50,50,54),Color32::from_rgb(228,231,236));
    ui.visuals_mut().widgets.hovered.bg_fill=settings_color(ctx,Color32::from_rgb(65,65,71),Color32::from_rgb(216,222,231));
    // 统一按钮：高度 28、圆角 7、内边距 12×5，无描边；默认按钮也套用这套样式。
    ui.spacing_mut().button_padding=egui::vec2(12.0,5.0);
    ui.spacing_mut().interact_size.y=28.0;
    {
        let fill=settings_color(ctx,Color32::from_rgb(50,50,54),Color32::from_rgb(228,231,236));
        let hover=settings_color(ctx,Color32::from_rgb(65,65,71),Color32::from_rgb(216,222,231));
        let widgets=&mut ui.visuals_mut().widgets;
        for (w,f) in [(&mut widgets.inactive,fill),(&mut widgets.hovered,hover),(&mut widgets.active,hover)] {
            w.corner_radius=egui::CornerRadius::same(7);
            w.weak_bg_fill=f;
            w.bg_stroke=egui::Stroke::NONE;
        }
    }
    ui.visuals_mut().selection.bg_fill=settings_color(ctx,Color32::from_rgb(45,105,165),Color32::from_rgb(209,226,248));
}
/// 设置页弹窗的外框：卡片底色、大圆角、细描边和阴影。
pub(crate) fn settings_modal_frame(ctx:&egui::Context)->egui::Frame{
    egui::Frame::new().fill(settings_color(ctx,Color32::from_rgb(36,36,40),Color32::WHITE)).corner_radius(14.0).inner_margin(egui::Margin::same(20))
        .stroke(egui::Stroke::new(1.0,settings_color(ctx,Color32::from_rgb(58,58,64),Color32::from_rgb(222,225,231))))
        .shadow(egui::Shadow{offset:[0,8],blur:28,spread:0,color:Color32::from_black_alpha(90)})
}
/// 弹窗标题栏：标题在左、关闭在右，下面一条分隔线。返回是否点了关闭。
pub(crate) fn settings_modal_title(ui:&mut egui::Ui,title:&str)->bool{
    let ctx=&ui.ctx().clone();
    let mut close=false;
    ui.horizontal(|ui|{
        ui.label(egui::RichText::new(title).size(16.0).strong().color(settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41))));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
            close=ui.add(egui::Button::new(egui::RichText::new("×").size(18.0)).frame(false)).on_hover_text(crate::tr!("关闭", "Close")).clicked();
        });
    });
    ui.add_space(4.0);settings_separator(ui);ui.add_space(6.0);
    close
}
/// 设置页分割线（样式由 settings_apply_style 统一设定）。
fn settings_separator(ui:&mut egui::Ui){ui.separator();}
/// 可点选的标签：开启时绿色底，关闭时描边灰字。
fn settings_toggle_chip(ui:&mut egui::Ui,text:&str,on:bool)->egui::Response{
    let ctx=&ui.ctx().clone();
    let label=text.to_string();
    let fg=if on{settings_color(ctx,Color32::from_rgb(127,214,155),Color32::from_rgb(29,122,60))}else{settings_color(ctx,Color32::from_gray(185),Color32::from_gray(80))};
    let fill=if on{settings_color(ctx,Color32::from_rgb(28,51,36),Color32::from_rgb(227,244,232))}else{Color32::TRANSPARENT};
    let stroke=if on{egui::Stroke::NONE}else{egui::Stroke::new(1.0,settings_color(ctx,Color32::from_rgb(60,60,66),Color32::from_rgb(214,218,225)))};
    ui.add(egui::Button::new(egui::RichText::new(label).size(12.0).color(fg)).fill(fill).stroke(stroke).corner_radius(13.0).min_size(egui::vec2(0.0,26.0)))
}
/// 功能页面对应的图标，与侧栏同一套。
/// 纹理缓存只按地址区分、不分尺寸：侧栏 23px 先加载后，36px 的卡片图标会被放大发糊，所以这里用独立地址。
fn settings_page_icon(page:usize)->egui::ImageSource<'static>{
    use crate::app::*;
    let (name,bytes):(&str,&'static [u8])=match page {
        CONTROL_CENTER_PAGE=>("control-center",include_bytes!("../assets/settings-icons/system/control-center.svg")),
        MUSIC_PAGE=>("music",include_bytes!("../assets/settings-icons/system/music.svg")),
        FOCUS_PAGE=>("focus",include_bytes!("../assets/settings-icons/system/focus.svg")),
        WATER_PAGE=>("health",include_bytes!("../assets/settings-icons/system/health.svg")),
        SHELF_PAGE=>("shelf",include_bytes!("../assets/settings-icons/system/shelf.svg")),
        TODO_PAGE=>("tasks",include_bytes!("../assets/settings-icons/system/tasks.svg")),
        MAIL_PAGE=>("mail",include_bytes!("../assets/settings-icons/system/mail.svg")),
        QUOTA_PAGE=>("quota",include_bytes!("../assets/settings-icons/system/quota.svg")),
        CALENDAR_PAGE=>("calendar",include_bytes!("../assets/settings-icons/system/calendar.svg")),
        PERFORMANCE_PAGE=>("performance",include_bytes!("../assets/settings-icons/system/performance.svg")),
        BLUETOOTH_PAGE=>("wireless",include_bytes!("../assets/device-icons/bluetooth-linear.svg")),
        _=>("weather",include_bytes!("../assets/settings-icons/system/weather.svg")),
    };
    egui::ImageSource::Bytes{uri:format!("bytes://settings-header-{name}.svg").into(),bytes:bytes.into()}
}

fn paint_wireless_settings_icon(ui:&egui::Ui,rect:egui::Rect,icon:egui::ImageSource<'static>){
    ui.painter().rect_filled(rect,rect.width()*0.25,Color32::from_rgb(57,118,211));
    egui::Image::new(icon).paint_at(ui,rect.shrink(rect.width()*0.15));
}

/// 设置分页对应的功能模块（页面序号）；通用、外观、位置、消息提醒、关于、页面管理不属于任何模块。
pub(crate) fn settings_tab_module(tab:usize)->Option<usize>{
    use crate::app::*;
    match tab {SETTINGS_TAB_CONTROL_CENTER=>Some(CONTROL_CENTER_PAGE),1=>Some(MUSIC_PAGE),2=>Some(FOCUS_PAGE),3=>Some(WATER_PAGE),4=>Some(TODO_PAGE),5=>Some(SHELF_PAGE),7=>Some(MAIL_PAGE),8=>Some(CALENDAR_PAGE),11=>Some(QUOTA_PAGE),12=>Some(WEATHER_PAGE),15=>Some(PERFORMANCE_PAGE),SETTINGS_TAB_WIRELESS=>Some(BLUETOOTH_PAGE),_=>None}
}

pub(crate) fn settings_label(ui:&mut egui::Ui,text:&str){
    let ctx=&ui.ctx().clone();
    ui.add_space(9.0);
    ui.label(egui::RichText::new(text).size(11.5).color(settings_color(ctx,Color32::from_gray(185),Color32::from_gray(70))));
    ui.add_space(2.0);
}
pub(crate) fn settings_control_row(ui:&mut egui::Ui,title:&str,label_width:f32,controls:impl FnOnce(&mut egui::Ui)->egui::Response)->egui::Response{
    ui.horizontal(|ui|{
        // 同一张卡片里的控件左缘对齐：标签列至少 SETTINGS_LABEL_W。
        let (label_rect,_)=ui.allocate_exact_size(egui::vec2(label_width.max(SETTINGS_LABEL_W),30.0),egui::Sense::hover());
        let content=controls(ui);
        let color=ui.visuals().text_color();
        let text=ui.painter().layout_no_wrap(title.to_owned(),egui::TextStyle::Body.resolve(ui.style()),color);
        ui.painter().galley(egui::pos2(label_rect.left(),content.rect.center().y-text.mesh_bounds.center().y),text,color);
        content
    }).inner
}
fn wechat_shortcut_control(ui: &mut egui::Ui, value: &mut String) {
    use crate::model::WechatWakeShortcut;
    ui.push_id("wechat-shortcut-control", |ui| {
        let state_id = ui.id().with("recorder");
        let manual_id = ui.id().with("manual");
        let active = ui.data(|d| d.get_temp::<egui::Id>(state_id));
        let mut manual = ui.data(|d| d.get_temp::<bool>(manual_id)).unwrap_or_default();
        let recording = active.is_some_and(|id| ui.memory(|m| m.has_focus(id)))
            && ui.input(|i| i.focused);
        if active.is_some() && !recording {
            ui.data_mut(|d| d.remove::<egui::Id>(state_id));
        }

        let mut clear = false;
        let response = settings_control_row(ui, crate::tr!("组合键", "Shortcut"), SETTINGS_LABEL_W, |ui| {
            let caption = if recording {
                crate::tr!("请按下组合键", "Press shortcut")
            } else if value.is_empty() {
                crate::tr!("点击设置", "Click to set")
            } else {
                value.as_str()
            };
            let mut button = egui::Button::new(caption).min_size(egui::vec2(138.0, 26.0));
            if recording {
                button = button.stroke(ui.visuals().selection.stroke);
            }
            let r = ui.add(button);
            if !value.is_empty() {
                clear = ui.small_button("×")
                    .on_hover_text(crate::tr!("清除微信组合键", "Clear WeChat shortcut")).clicked();
            }
            r
        });
        let mut stop = active.is_some() && !recording;
        if recording {
            let outside_click = ui.input(|i| {
                i.pointer.any_pressed() && !i.pointer.interact_pos().is_some_and(|p| response.rect.contains(p))
            });
            if outside_click {
                stop = true;
            } else {
                let event = ui.input(|i| i.events.iter().rev().find_map(|event| match event {
                    egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } => Some((*key, *modifiers)),
                    _ => None,
                }));
                if let Some((key, modifiers)) = event {
                    let key_name = key.name();
                    let mut parts = Vec::with_capacity(4);
                    if modifiers.ctrl { parts.push("Ctrl"); }
                    if modifiers.alt { parts.push("Alt"); }
                    if modifiers.shift { parts.push("Shift"); }
                    parts.push(key_name);
                    let candidate = parts.join("+");
                    if key == egui::Key::Escape || (!modifiers.mac_cmd && WechatWakeShortcut::parse(&candidate).is_some()) {
                        ui.input_mut(|i| i.consume_key(modifiers, key));
                        if key != egui::Key::Escape { *value = candidate; }
                        stop = true;
                    }
                }
            }
        } else if response.clicked() && !stop && !clear {
            response.request_focus();
            ui.data_mut(|d| d.insert_temp(state_id, response.id));
            ui.ctx().request_repaint();
        }
        if clear {
            value.clear();
            stop = true;
        }
        if stop {
            if let Some(id) = active { ui.memory_mut(|m| m.surrender_focus(id)); }
            ui.data_mut(|d| d.remove::<egui::Id>(state_id));
            ui.ctx().request_repaint();
        }
        settings_control_row(ui, "", SETTINGS_LABEL_W, |ui| {
            ui.horizontal(|ui| {
                let r = ui.small_button(if manual {
                    crate::tr!("收起手动输入", "Hide manual input")
                } else {
                    crate::tr!("手动输入", "Enter manually")
                });
                if r.clicked() {
                    manual = !manual;
                    ui.data_mut(|d| d.insert_temp(manual_id, manual));
                }
                if manual {
                    ui.add(egui::TextEdit::singleline(value).desired_width(124.0).char_limit(48)
                        .hint_text("Ctrl+Alt+W"));
                }
                r
            }).inner
        });
    });
}

fn mail_connection_choice(ui: &mut egui::Ui, id_salt: impl std::hash::Hash, use_windows_proxy: &mut bool) -> bool {
    let before = *use_windows_proxy;
    let direct = crate::tr!("直连（默认）", "Direct (default)");
    let proxy = crate::tr!("使用 Windows 手动代理", "Use Windows manual proxy");
    settings_control_row(ui, crate::tr!("连接方式", "Connection"), 56.0, |ui| {
        egui::ComboBox::from_id_salt(id_salt).width(170.0)
            .selected_text(if before { proxy } else { direct })
            .show_ui(ui, |ui| {
                ui.selectable_value(use_windows_proxy, false, direct);
                ui.selectable_value(use_windows_proxy, true, proxy);
            }).response
    });
    *use_windows_proxy != before
}
fn setting_number<N:egui::emath::Numeric>(ui:&mut egui::Ui,title:&str,value:&mut N,min:N,max:N,suffix:&str,speed:f64)->bool{
    let mut changed=false;
    settings_control_row(ui,title,80.0,|ui|{
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
            ui.allocate_ui_with_layout(egui::vec2(140.0,30.0),egui::Layout::left_to_right(egui::Align::Center),|ui|{
                changed=number_stepper(ui,value,min,max,suffix,N::from_f64(speed),76.0);
            });
        }).response
    });
    changed
}
fn number_stepper<N:egui::emath::Numeric>(ui:&mut egui::Ui,value:&mut N,min:N,max:N,suffix:&str,step:N,field_width:f32)->bool{
    let ctx=&ui.ctx().clone();
    let mut changed=false;
    ui.scope(|ui|{
        ui.spacing_mut().item_spacing.x=6.0;
        ui.spacing_mut().button_padding=egui::vec2(4.0,2.0);
        let button=|text|egui::Button::new(egui::RichText::new(text).size(16.0).color(settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41))))
            .fill(settings_color(ctx,Color32::from_rgb(48,48,51),Color32::from_rgb(229,232,238))).stroke(egui::Stroke::NONE).corner_radius(13.0);
        let decrease=ui.add_enabled(*value>min,button("−").min_size(egui::vec2(26.0,26.0))).on_hover_text(crate::tr!("减少", "Decrease"));
        if decrease.clicked(){
            *value=N::from_f64((value.to_f64()-step.to_f64()).max(min.to_f64()));changed=true;
        }
        let field=ui.add_sized([field_width,28.0],egui::DragValue::new(value).range(min..=max).speed(step.to_f64()).suffix(suffix).fixed_decimals(if N::INTEGRAL{0}else{2}));
        changed|=field.changed();
        if ui.add_enabled(*value<max,button("+").min_size(egui::vec2(26.0,26.0))).on_hover_text(crate::tr!("增加", "Increase")).clicked(){
            *value=N::from_f64((value.to_f64()+step.to_f64()).min(max.to_f64()));changed=true;
        }
    });
    changed
}
/// 时刻加减器（一天中的分钟数，15 分钟一档，跨午夜循环），中间可直接输入 12:30。
pub(crate) fn time_stepper(ui:&mut egui::Ui,value:&mut u32,id:&str)->bool{
    let ctx=&ui.ctx().clone();
    let mut changed=false;
    ui.push_id(id,|ui|{
        ui.spacing_mut().item_spacing.x=6.0;
        ui.spacing_mut().button_padding=egui::vec2(4.0,2.0);
        let button=|text|egui::Button::new(egui::RichText::new(text).size(16.0).color(settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41))))
            .fill(settings_color(ctx,Color32::from_rgb(48,48,51),Color32::from_rgb(229,232,238))).stroke(egui::Stroke::NONE).corner_radius(13.0);
        if ui.add(button("−").min_size(egui::vec2(26.0,26.0))).on_hover_text(crate::tr!("提前 15 分钟", "15 minutes earlier")).clicked(){*value=(*value+1440-15)%1440;changed=true;}
        let field=ui.add_sized([56.0,28.0],egui::DragValue::new(value).range(0..=1439).speed(1.0)
            .custom_formatter(|v,_|{let m=v as u32;format!("{:02}:{:02}",m/60,m%60)})
            .custom_parser(|t|{let (h,m)=t.trim().split_once([':','：'])?;Some((h.parse::<u32>().ok()?.min(23)*60+m.parse::<u32>().ok()?.min(59)) as f64)}));
        changed|=field.changed();
        if ui.add(button("+").min_size(egui::vec2(26.0,26.0))).on_hover_text(crate::tr!("推后 15 分钟", "15 minutes later")).clicked(){*value=(*value+15)%1440;changed=true;}
    });
    changed
}
fn setting_choices(ui:&mut egui::Ui,title:&str,value:&mut u32,values:[u32;3],unit:&str){
    let labels=values.map(|v|format!("{v} {unit}"));
    let options:Vec<(u32,&str)>=values.iter().zip(labels.iter()).map(|(v,l)|(*v,l.as_str())).collect();
    settings_control_row_right(ui,title,|ui|{settings_segmented(ui,value,&options,62.0);});
}
/// 设置页分页序号。岛上入口和测试按序号跳转。
pub(crate) const SETTINGS_TAB_APPEARANCE: usize = 13;
pub(crate) const SETTINGS_TAB_POSITION: usize = 14;
pub(crate) const SETTINGS_TAB_PAGES: usize = 10;
pub(crate) const SETTINGS_TAB_WIRELESS: usize = 16;
#[cfg_attr(not(feature="sdk-js"),allow(dead_code))]
pub(crate) const SETTINGS_TAB_PLUGINS: usize = 17;
#[cfg(feature="sdk-js")]
pub(crate) const SETTINGS_TAB_PLUGIN_DETAIL: usize = 18;
/// 侧栏：一项就是一页，待办与置物（4、5）合成一页；
/// 插件和关于固定在左下角，上方一条细线和功能页分开。
/// 第四列是这一项之前的分组标题。
pub(crate) const SETTINGS_TAB_CONTROL_CENTER: usize = 19;

fn settings_groups()->[(&'static str,usize,usize,&'static str);15 + cfg!(feature="sdk-js") as usize] {
    [
        (crate::tr!("通用", "General"),0,0,crate::tr!("岛仔", "Daozai")),
        (crate::tr!("外观", "Appearance"),SETTINGS_TAB_APPEARANCE,SETTINGS_TAB_APPEARANCE,""),
        (crate::tr!("位置", "Position"),SETTINGS_TAB_POSITION,SETTINGS_TAB_POSITION,""),
        (crate::tr!("页面管理", "Pages"),SETTINGS_TAB_PAGES,SETTINGS_TAB_PAGES,""),
        (crate::tr!("音乐", "Music"),1,1,crate::tr!("功能", "Features")),
        (crate::tr!("工作台", "Workbench"),SETTINGS_TAB_CONTROL_CENTER,SETTINGS_TAB_CONTROL_CENTER,""),
        (crate::tr!("待办与置物", "Tasks & Shelf"),4,5,""),
        (crate::tr!("消息提醒", "Notifications"),6,6,""),
        (crate::tr!("邮箱", "Mail"),7,7,""),
        (crate::tr!("日程", "Calendar"),8,8,""),
        (crate::tr!("AI 额度", "AI Usage"),11,11,""),
        (crate::tr!("天气", "Weather"),12,12,""),
        (crate::tr!("系统性能", "Performance"),15,15,""),
        (crate::tr!("无线设备", "Wireless Devices"),SETTINGS_TAB_WIRELESS,SETTINGS_TAB_WIRELESS,""),
        #[cfg(feature="sdk-js")]
        (crate::tr!("插件", "Plugins"),SETTINGS_TAB_PLUGINS,SETTINGS_TAB_PLUGINS,""),
        (crate::tr!("关于", "About"),9,9,""),
    ]
}
const SETTINGS_BOTTOM_ROWS: usize = if cfg!(feature="sdk-js") { 2 } else { 1 };
/// 分页标题；合并页（3→2、5→4）显示合并后的名字。
fn settings_tab_title(tab:usize)->&'static str{
    settings_groups().iter().find(|(_,start,end,_)|(*start..=*end).contains(&tab)).map_or(crate::tr!("通用", "General"),|g|g.0)
}
#[cfg(test)]
pub(crate) fn settings_tab_group_for_tests(tab:usize)->&'static str{settings_tab_title(tab)}

fn settings_sidebar_row(
    ui: &mut egui::Ui, name: &str, icon: egui::ImageSource<'static>, row_h: f32,
    selected: bool, wireless: bool, plugin: Option<&str>,
    #[cfg(feature="sdk-js")] navigation_icon: Option<&crate::sdk_spike::local::NavigationIcon>,
) -> egui::Response {
    let ctx = ui.ctx().clone();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), name));
    if selected || response.hovered() {
        let fill = if selected {
            settings_color(&ctx, Color32::from_rgb(43,43,46), Color32::from_rgb(214,221,232))
        } else {
            settings_color(&ctx, Color32::from_rgb(30,30,33), Color32::from_rgb(225,230,238))
        };
        ui.painter().rect_filled(rect, 7.0, fill);
    }
    let icon_bg = egui::Rect::from_center_size(egui::pos2(rect.left()+21.0,rect.center().y),egui::vec2(23.0,23.0));
    if let Some(id) = plugin {
        settings_plugin_icon(ui, icon_bg, id, #[cfg(feature="sdk-js")] navigation_icon);
    }
    else if wireless { paint_wireless_settings_icon(ui, icon_bg, icon); }
    else { egui::Image::new(icon).paint_at(ui, icon_bg); }
    let color = if selected {
        settings_color(&ctx, Color32::WHITE, Color32::from_rgb(30,34,41))
    } else {
        settings_color(&ctx, Color32::from_gray(225), Color32::from_gray(55))
    };
    let mut text_clip = rect.shrink2(egui::vec2(5.0,0.0));
    #[cfg(feature="sdk-js")]
    if plugin.is_some() {
        text_clip.max.x -= 38.0;
        crate::sdk_spike::local::sidebar_plugin_tag(ui, rect);
    }
    ui.painter().with_clip_rect(text_clip).text(
        egui::pos2(rect.left()+40.0,rect.center().y), egui::Align2::LEFT_CENTER, name,
        egui::FontId::proportional(13.0), color,
    );
    response
}

fn settings_plugin_icon(
    ui: &egui::Ui, rect: egui::Rect, id: &str,
    #[cfg(feature="sdk-js")] navigation_icon: Option<&crate::sdk_spike::local::NavigationIcon>,
) {
    let painter = ui.painter();
    #[cfg(feature="sdk-js")]
    if let Some(icon) = navigation_icon {
        let [r, g, b] = icon.background();
        painter.rect_filled(rect, 6.0, Color32::from_rgb(r, g, b));
        crate::plugin_canvas_ui::draw_navigation_icon(painter, rect, icon.commands(), Color32::WHITE);
        return;
    }
    let bg = match id {
        "daozai.notes" => Color32::from_rgb(181, 119, 37),
        "daozai.gold" => Color32::from_rgb(162, 114, 24),
        "daozai.live-pay" => Color32::from_rgb(34, 142, 101),
        "daozai.world-clock" => Color32::from_rgb(57, 126, 175),
        _ => Color32::from_rgb(102, 86, 171),
    };
    painter.rect_filled(rect, 6.0, bg);
    let at = |x, y| rect.min + egui::vec2(x, y);
    let stroke = egui::Stroke::new(1.3, Color32::WHITE);
    let line = |a, b| { painter.line_segment([a, b], stroke); };
    let box_outline = |a, b| {
        painter.rect_stroke(egui::Rect::from_min_max(a, b), 2.0, stroke, egui::StrokeKind::Inside);
    };
    match id {
        "daozai.notes" => {
            box_outline(at(6.0, 5.0), at(17.0, 18.0));
            line(at(9.0, 9.0), at(14.0, 9.0));
            line(at(9.0, 12.0), at(14.0, 12.0));
            line(at(9.0, 15.0), at(12.0, 15.0));
        }
        "daozai.gold" => {
            painter.add(egui::Shape::closed_line(vec![at(4.5, 15.5), at(7.5, 8.0),
                at(15.5, 8.0), at(18.5, 15.5)], stroke));
            line(at(9.0, 10.5), at(14.0, 10.5));
        }
        "daozai.live-pay" => {
            box_outline(at(4.5, 6.0), at(18.5, 17.0));
            painter.circle_stroke(rect.center(), 2.6, stroke);
        }
        "daozai.world-clock" => {
            let center = rect.center();
            painter.circle_stroke(center, 6.5, stroke);
            line(at(11.5, 7.5), center);
            line(center, at(14.5, 13.0));
        }
        _ => {
            box_outline(at(6.0, 6.0), at(17.0, 17.0));
            line(at(11.5, 9.0), at(11.5, 14.0));
            line(at(9.0, 11.5), at(14.0, 11.5));
        }
    }
}

impl App {
    fn settings_group_visible(&self,start:usize,end:usize)->bool{
        (start..=end).any(|tab|settings_tab_module(tab).is_none_or(|page|crate::app::page_available(page) && !self.settings.hidden_settings_pages[page]))
    }

    fn settings_sidebar_builtin(
        &mut self, ui: &mut egui::Ui, (name, start, end): (&str, usize, usize),
        row_h: f32, row_gap: f32,
    ) {
        let icon = match start {
            SETTINGS_TAB_CONTROL_CENTER=>egui::include_image!("../assets/settings-icons/system/control-center.svg"),
            SETTINGS_TAB_WIRELESS=>egui::include_image!("../assets/device-icons/bluetooth-linear.svg"),
            0=>egui::include_image!("../assets/settings-icons/system/general.svg"),
            11=>egui::include_image!("../assets/settings-icons/system/quota.svg"),
            10=>egui::include_image!("../assets/settings-icons/system/pages.svg"),
            1=>egui::include_image!("../assets/settings-icons/system/music.svg"),
            2=>egui::include_image!("../assets/settings-icons/system/focus.svg"),
            4=>egui::include_image!("../assets/settings-icons/system/tasks.svg"),
            6=>egui::include_image!("../assets/settings-icons/system/notifications.svg"),
            15=>egui::include_image!("../assets/settings-icons/system/performance.svg"),
            12=>egui::include_image!("../assets/settings-icons/system/weather.svg"),
            7=>egui::include_image!("../assets/settings-icons/system/mail.svg"),
            8=>egui::include_image!("../assets/settings-icons/system/calendar.svg"),
            SETTINGS_TAB_APPEARANCE=>egui::include_image!("../assets/settings-icons/system/appearance.svg"),
            SETTINGS_TAB_POSITION=>egui::include_image!("../assets/settings-icons/system/position.svg"),
            #[cfg(feature="sdk-js")]
            SETTINGS_TAB_PLUGINS=>egui::include_image!("../assets/settings-icons/system/shelf.svg"),
            _=>egui::include_image!("../assets/settings-icons/system/about.svg"),
        };
        #[cfg(feature="sdk-js")]
        let icon = settings_tab_module(start).and_then(|page|self.plugins.appearance_icon(page,true)).unwrap_or(icon);
        let selected = (start..=end).contains(&self.settings_tab);
        let response = settings_sidebar_row(
            ui, name, icon, row_h, selected, start == SETTINGS_TAB_WIRELESS, None,
            #[cfg(feature="sdk-js")]
            None,
        );
        #[cfg(all(windows, feature="sdk-js"))]
        let opened_listings = start == SETTINGS_TAB_PLUGINS && self.plugins.sidebar_market_listings(ui, &response);
        #[cfg(not(all(windows, feature="sdk-js")))]
        let opened_listings = false;
        if opened_listings || (response.clicked() && !selected) {
            self.settings_tab = start;
            #[cfg(feature="sdk-js")]
            { self.settings_plugin = None; }
        }
        ui.add_space(row_gap);
    }

    #[cfg(feature="sdk-js")]
    fn apply_settings_navigation(&mut self, route: crate::sdk_spike::local::SettingsNavigation) {
        use crate::sdk_spike::local::SettingsNavigation;
        match route {
            SettingsNavigation::Tab(tab) => {
                self.settings_tab = tab;
                self.settings_plugin = None;
            }
            SettingsNavigation::Plugin(id) => self.open_plugin_settings(&id),
            SettingsNavigation::OpenStatus(id) => self.show_status_page(&id),
        }
    }

    /// 功能页顶部卡片：名称、说明和开启状态。开关统一在「页面管理」；关闭时这里给出「开启」入口。
    /// 返回功能是否开启，调用方据此把下面的设置置灰。
    fn settings_feature_header(&mut self,ui:&mut egui::Ui,page:usize,description:&str,extra:impl FnOnce(&mut Self,&mut egui::Ui))->bool{
        let ctx=&ui.ctx().clone();
        let on=self.module_on(page);
        let (mut enable,mut open)=(false,false);
        settings_card(ui,|ui|{
            ui.horizontal(|ui|{
                let icon=settings_page_icon(page);
                #[cfg(feature="sdk-js")]
                let icon=self.plugins.appearance_icon(page,false).unwrap_or(icon);
                if page==crate::app::BLUETOOTH_PAGE {
                    let (rect,_)=ui.allocate_exact_size(egui::vec2(36.0,36.0),egui::Sense::hover());
                    paint_wireless_settings_icon(ui,rect,icon);
                }else{
                    ui.add(egui::Image::new(icon).fit_to_exact_size(egui::vec2(36.0,36.0)));
                }
                ui.add_space(4.0);
                ui.vertical(|ui|{
                    if crate::locale::is_english() {
                        ui.set_max_width((ui.available_width()-108.0).max(112.0));
                    }
                    ui.spacing_mut().item_spacing.y=2.0;
                    ui.label(egui::RichText::new(self.navigation_page_name(page)).size(15.0).strong().color(settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41))));
                    ui.label(egui::RichText::new(description).size(11.5).color(settings_color(ctx,Color32::from_gray(175),Color32::from_gray(90))));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                    // 每个功能卡片同一个位置：开着时「打开」跳到岛上对应页面，关着时「开启」。
                    if on {open=ui.button(crate::tr!("打开", "Open")).on_hover_text(crate::tr!("在岛上打开「{}」", "Open {} on the island"; self.navigation_page_name(page))).clicked();extra(self,ui);} else {enable=ui.button(crate::tr!("开启", "Enable")).clicked();}
                    settings_state_chip(ui,on);
                });
            });
            if !on {
                ui.label(egui::RichText::new(crate::tr!("「{}」已关闭，不会在后台同步或提醒", "{} is off. Background syncing and alerts are paused."; self.navigation_page_name(page))).size(12.0).color(settings_color(ctx,Color32::from_rgb(238,181,91),Color32::from_rgb(139,88,12))));
            }
        });
        if enable {self.set_page_visible(page,true);}
        if open {
            self.settings_open=false;
            match page {
                crate::app::CALENDAR_PAGE => self.open_calendar(None),
                crate::app::CONTROL_CENTER_PAGE => self.show_workbench(),
                crate::app::SHELF_PAGE => {
                    self.shelf_tab=0;
                    self.show_page(page);
                }
                _ => self.show_page(page),
            }
        }
        self.module_on(page)
    }
    pub fn settings_ui(&mut self,ctx:&egui::Context,autostart:impl Into<crate::model::AutostartState>){
        let autostart=autostart.into();
        if matches!(self.settings_tab, 2 | 3) { self.settings_tab = SETTINGS_TAB_PAGES; }
        // 设置弹窗独立于页面的灰显区域。模块关掉后撤下弹窗，避免继续操作。
        if !self.module_on(crate::app::MAIL_PAGE) {self.mail.form.open=false;}
        if !self.module_on(crate::app::CALENDAR_PAGE) {self.calendar.form.dismiss_add_dialog();}
        if !self.module_on(crate::app::QUOTA_PAGE)&&self.quota.connect_open {self.quota_close_connection();}
        if !self.settings_open{
            self.window_layout().close();
            self.weather_source.close();
        }
        self.updates.poll(ctx);
        self.updates.dialog_ui(ctx);
        if !self.settings_open{return;}
        let id=egui::ViewportId::from_hash_of("daozai-settings");
        let focus_requested=std::mem::take(&mut self.settings_focus_requested);
        let opening=self.window_layout().open();
        ctx.show_viewport_immediate(id,egui::ViewportBuilder::default().with_title(crate::tr!("岛仔设置", "Daozai Settings")).with_icon(theme::app_icon()).with_inner_size([690.0,560.0]).with_min_inner_size([600.0,450.0]).with_visible(false).with_active(false).with_window_level(egui::WindowLevel::Normal),|ctx,_|{
            let restored=opening && self.window_layout().restore(ctx);
            if !restored{self.window_layout().observe(ctx);}
            let dark=self.settings.settings_theme.dark(crate::settings_theme::system_dark(ctx));
            let original_style=ctx.style();
            let mut style=(*original_style).clone();
            style.visuals=if dark{egui::Visuals::dark()}else{egui::Visuals::light()};
            // 侧栏与正文之间的竖线、弹窗里的分隔线都用这条淡线；浅色模式不再是一条深灰粗线。
            // 侧栏边框已去掉，这里是唯一的一条：浅色模式一条淡线，深色模式不画线，靠两块底色区分。
            style.visuals.widgets.noninteractive.bg_stroke=if dark{egui::Stroke::NONE}else{egui::Stroke::new(1.0,Color32::from_rgb(226,229,234))};
            ctx.set_style(style);
            ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if dark{egui::SystemTheme::Dark}else{egui::SystemTheme::Light}));
            if self.settings.settings_theme==crate::settings_theme::SettingsTheme::System {
                ctx.request_repaint_after(std::time::Duration::from_secs(1));
            }
            if focus_requested {
                // Glow 在首帧交换缓冲后执行窗口命令，避免先显示白色空窗口。
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            if ctx.input(|i|i.viewport().close_requested()){self.settings_open=false;self.quota_close_connection();self.calendar.form.dismiss_add_dialog();}
            let before=format!("{:?}",self.settings);
            #[cfg(all(windows, feature="sdk-js"))]
            ctx.request_repaint_after(self.plugins.poll_market_listings());
            #[cfg(feature="sdk-js")]
            let plugin_pages: Vec<_> = self.plugins.standalone_settings_pages()
                .map(|(id, name)| (id.to_owned(), name.to_owned())).collect();
            #[cfg(not(feature="sdk-js"))]
            let plugin_pages: &[(String, String)] = &[];
            #[cfg(feature="sdk-js")]
            if self.settings_tab == SETTINGS_TAB_PLUGIN_DETAIL
                && !plugin_pages.iter().any(|(id, _)| self.settings_plugin.as_ref() == Some(id))
            {
                self.settings_tab = SETTINGS_TAB_PLUGINS;
                self.settings_plugin = None;
            }
            egui::SidePanel::left("settings-sidebar").resizable(false).exact_width(180.0).frame(egui::Frame::new().fill(settings_color(ctx,Color32::from_rgb(29,29,32),Color32::from_rgb(237,239,243))).stroke(egui::Stroke::NONE).inner_margin(egui::Margin::symmetric(10,12))).show(ctx,|ui|{
                ui.add_space(2.0);
                let groups = settings_groups();
                let builtin_rows=groups.iter().filter(|&&(_,start,end,_)|self.settings_group_visible(start,end)).count();
                #[cfg(feature="sdk-js")]
                let plugin_rows=plugin_pages.iter().filter(|(id,_)|!self.plugins.status_page_settings_hidden(id)).count();
                #[cfg(not(feature="sdk-js"))]
                let plugin_rows=0;
                let per=(ui.available_height()-80.0)/(builtin_rows+plugin_rows) as f32;
                let row_h=(per-6.0).clamp(20.0,32.0);
                let row_gap=(per-3.0-row_h).clamp(0.0,3.0);
                let (main, bottom) = groups.split_at(groups.len()-SETTINGS_BOTTOM_ROWS);
                let (general, features) = main.split_at(4);
                let builtin_order = self.settings.page_order;
                let plugin_order = self.settings.plugin_page_order.clone();
                let order = crate::model::ordered_pages(&builtin_order, &plugin_order, plugin_pages.iter().map(|(id, _)| id.as_str()));
                let footer_height = bottom.len() as f32*(row_h+row_gap+ui.spacing().item_spacing.y)+17.0;
                let main_height = (ui.available_height()-footer_height).max(0.0);
                egui::ScrollArea::vertical().id_salt("settings-sidebar-scroll").max_height(main_height)
                    .auto_shrink([false,false]).show(ui, |ui| {
                        let heading = |ui: &mut egui::Ui, label: &str, space| {
                            ui.add_space(space);
                            let color = settings_color(ui.ctx(), Color32::from_gray(150), Color32::from_gray(105));
                            ui.label(egui::RichText::new(label).size(11.0).color(color));
                            ui.add_space(3.0);
                        };
                        heading(ui, general[0].3, 2.0);
                        for &(name, start, end, _) in general {
                            if self.settings_group_visible(start,end) {
                                self.settings_sidebar_builtin(ui, (name, start, end), row_h, row_gap);
                            }
                        }
                        heading(ui, features[0].3, 8.0);
                        let mut shown = std::collections::HashSet::new();
                        for page in order {
                            match page {
                                crate::model::OrderedPage::Builtin(page) => {
                                    // 消息提醒没有岛上页面，在邮箱入口前显示。
                                    let tab = crate::app::PAGE_SETTINGS_TABS[page];
                                    for &(name, start, end, _) in features.iter().filter(|&&(_, start, end, _)| {
                                        (start..=end).contains(&tab) || (start == 6 && page == crate::app::MAIL_PAGE)
                                    }) {
                                        if shown.insert(start) {
                                            if self.settings_group_visible(start,end) {
                                                self.settings_sidebar_builtin(ui, (name, start, end), row_h, row_gap);
                                            }
                                        }
                                    }
                                }
                                crate::model::OrderedPage::Plugin(_plugin_id) => {
                                    #[cfg(feature="sdk-js")]
                                    {
                                        let Some((id, name)) = plugin_pages.iter().find(|(id, _)| id == _plugin_id) else { continue; };
                                        if self.plugins.status_page_settings_hidden(id) {continue;}
                                        let selected = self.settings_tab == SETTINGS_TAB_PLUGIN_DETAIL
                                            && self.settings_plugin.as_ref() == Some(id);
                                        let icon = egui::include_image!("../assets/settings-icons/system/shelf.svg");
                                        let response = ui.push_id(("plugin-settings-sidebar", id), |ui| {
                                            settings_sidebar_row(
                                                ui, name, icon, row_h, selected, false, Some(id),
                                                self.plugins.navigation_icon(id),
                                            ).on_hover_text(name)
                                        }).inner;
                                        if selected && focus_requested && !ui.clip_rect().contains_rect(response.rect) {
                                            response.scroll_to_me(Some(egui::Align::Center));
                                        }
                                        if response.clicked() && !selected { self.open_plugin_settings(id); }
                                        ui.add_space(row_gap);
                                    }
                                }
                            }
                        }
                    });
                ui.add_space(4.0);
                ui.painter().hline(ui.max_rect().x_range().shrink(4.0), ui.cursor().top(), egui::Stroke::new(1.0,
                    settings_color(ctx, Color32::from_rgb(46,46,51), Color32::from_rgb(218,222,229))));
                ui.add_space(9.0);
                for &(name, start, end, _) in bottom {
                    self.settings_sidebar_builtin(ui, (name, start, end), row_h, row_gap);
                }
            });
            egui::CentralPanel::default().frame(egui::Frame::new().fill(settings_color(ctx,Color32::from_rgb(25,25,27),Color32::from_rgb(246,247,249))).inner_margin(egui::Margin::symmetric(22,16))).show(ctx,|ui|{
                settings_apply_style(ui);
                #[cfg(feature="sdk-js")]
                let plugin = plugin_pages.iter().find(|(id, _)| {
                    self.settings_tab == SETTINGS_TAB_PLUGIN_DETAIL && self.settings_plugin.as_ref() == Some(id)
                });
                let title = settings_tab_title(self.settings_tab);
                #[cfg(feature="sdk-js")]
                let title = plugin.map_or(title, |(_, name)| name.as_str());
                ui.horizontal(|ui|{
                    let label = egui::RichText::new(title).size(18.0).strong()
                        .color(settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41)));
                    #[cfg(feature="sdk-js")]
                    if let Some((id, _)) = plugin {
                        let can_open = self.plugins.status_pages().any(|(page, _)| page == id);
                        let title_width = (ui.available_width() - if can_open { 106.0 } else { 0.0 }).max(90.0);
                        ui.allocate_ui_with_layout(egui::vec2(title_width, 24.0),
                            egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.scope(|ui| {
                                    ui.set_max_width((title_width - 58.0).max(20.0));
                                    ui.add(egui::Label::new(label).truncate()).on_hover_text(title);
                                });
                                crate::sdk_spike::local::plugin_tag(ui);
                            });
                        if can_open {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.button(crate::tr!("打开功能页", "Open Page")).clicked() {
                                    self.settings_open = false;
                                    self.show_status_page(id);
                                }
                            });
                        }
                        return;
                    }
                    ui.label(label);
                    // 插件页：「集市 / 已安装」切换放在标题同一行的右侧。
                    #[cfg(feature="sdk-js")]
                    if self.settings_tab==SETTINGS_TAB_PLUGINS {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|self.plugins.header_tabs(ui));
                    }
                });
                ui.add_space(6.0);
                // 置物（5）并入待办（4），沿用旧序号打开对应页面。
                let tab=match self.settings_tab {5=>4,t=>t};
                let scroll = egui::ScrollArea::vertical().auto_shrink([false,false]);
                #[cfg(feature="sdk-js")]
                let scroll = if let Some((id, _)) = plugin { scroll.id_salt(("settings-plugin-scroll", id)) }
                    else { scroll.id_salt(("settings-scroll",tab)) };
                #[cfg(all(windows, feature="sdk-js"))]
                let scroll = if tab == SETTINGS_TAB_PLUGINS && plugin.is_none() {
                    scroll.id_salt(self.plugins.settings_scroll_id(ui))
                } else { scroll };
                #[cfg(not(feature="sdk-js"))]
                let scroll = scroll.id_salt(("settings-scroll",tab));
                let _scroll_output=scroll.show(ui,|ui|{
                    // 右侧给滚动条留出空隙，卡片和开关不会被它压住。
                    ui.set_width((ui.available_width()-12.0).max(240.0));
                    #[cfg(feature="sdk-js")]
                    if let Some((id, _)) = plugin {
                        self.plugins.standalone_settings(ui, id);
                        return;
                    }
                    #[cfg(any(feature="sdk-js",feature="sdk-wasm"))]
                    if tab==4 {crate::sdk_spike::live_settings(ui);}
                    match tab {
                    SETTINGS_TAB_CONTROL_CENTER=>{
                        self.settings_feature_header(ui,crate::app::CONTROL_CENTER_PAGE,crate::tr!("图片处理、后台任务与系统控制", "Image tools, background tasks, and system controls"),|_,_|{});
                        settings_card(ui,|ui|{
                            settings_hint(ui,crate::tr!("在页面管理中调整工作台的顺序。关闭后停止 AI 操作，已提交的图片任务继续处理。", "Reorder the Workbench in Pages. Turning it off stops AI actions while queued image tasks finish."));
                        });
                    }
                    15=>{
                        let on=self.settings_feature_header(ui,crate::app::PERFORMANCE_PAGE,crate::tr!("查看硬件负载和实时吞吐量", "Hardware load and throughput in real time"),|_,_|{});
                        ui.add_enabled_ui(on,|ui|self.performance_settings(ui));
                    }
                    SETTINGS_TAB_WIRELESS=>{
                        let on=self.settings_feature_header(ui,crate::app::BLUETOOTH_PAGE,crate::tr!("查看蓝牙电量和 2.4G 接收器状态", "Bluetooth battery levels and 2.4 GHz receiver status"),|_,_|{});
                        #[cfg(all(windows,feature="sdk-js"))]
                        self.plugins.wireless_settings(ui, &self.wireless_enhancement, on);
                        ui.add_enabled_ui(on,|ui|{
                            settings_label(ui,crate::tr!("岛上常驻", "Always on the Island"));
                            settings_card(ui,|ui|{
                                resident_setting_row(ui,crate::tr!("无线设备电量", "Wireless Battery Levels"),
                                    crate::tr!("收起时显示耳机、鼠标等设备的电量，最多两台。台式机也可用",
                                        "When collapsed, show battery levels for up to two devices, such as headphones or a mouse. Works on desktops."),
                                    on,&mut self.settings.show_bluetooth);
                                if self.settings.show_bluetooth {
                                    settings_separator(ui);
                                    self.wireless_resident_settings(ui);
                                }
                            });
                            settings_label(ui,crate::tr!("电量提醒", "Battery Alerts"));
                            settings_card(ui,|ui|{
                                setting_row(ui,crate::tr!("岛上提示", "Island Alerts"),crate::tr!("接上电源、充满或电量偏低时提醒", "Show alerts when plugged in, fully charged, or low"),&mut self.settings.bluetooth_battery_notifications);
                            });
                        });
                    }
                    #[cfg(feature="sdk-js")]
                    SETTINGS_TAB_PLUGINS=>{
                        let on=self.module_on(crate::app::TODO_PAGE);
                        let calendar_on=self.module_on(crate::app::CALENDAR_PAGE);
                        let quota_on=self.quota_active();
                        if let Some(route)=self.plugins.manage(ui,on,calendar_on,quota_on,
                            #[cfg(all(windows,feature="sdk-material"))] self.material_active_id.as_deref().filter(|_| self.material_capture_forced),
                        ){self.apply_settings_navigation(route);}
                    }
                    12=>{
                        let on=self.settings_feature_header(ui,crate::app::WEATHER_PAGE,crate::tr!("当地天气与七日预报", "Local weather and a seven-day forecast"),|_,_|{});
                        ui.add_space(4.0);
                        ui.add_enabled_ui(on,|ui|self.weather_settings(ui));
                    }
                    11=>{
                        let on=self.settings_feature_header(ui,crate::app::QUOTA_PAGE,crate::tr!("每 3 分钟自动更新剩余额度", "Refresh remaining usage every 3 minutes"),|_,_|{});
                        ui.add_space(4.0);
                        ui.add_enabled_ui(on,|ui|{
                            self.quota_settings(ui);
                            #[cfg(feature="sdk-js")]
                            self.plugins.settings(ui,"quota",on);
                        });
                    }
                    SETTINGS_TAB_PAGES=>{
                        ui.label(egui::RichText::new(crate::tr!("选择需要的页面和状态组件。", "Choose which pages and status items to show.")).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                        // 岛上显示：收起时的常驻内容在这里统一排序和开关；岛上歌词属于音乐的显示方式，在音乐页设置。
                        settings_label(ui,crate::tr!("岛上显示", "Island Display"));
                        settings_card(ui,|ui|{
                            self.resident_order_settings(ui);
                            ui.separator();
                            setting_row(ui,crate::tr!("时间", "Time"),crate::tr!("关闭后仍可在展开顶栏查看", "Time stays visible in the expanded header"),&mut self.settings.show_clock);
                            ui.separator();
                            setting_row(ui,crate::tr!("电脑电量", "Computer Battery"),
                                crate::tr!("显示电脑自带电池的电量，无电池时自动隐藏", "Show this computer’s battery level. Hidden if it has no battery."),
                                &mut self.settings.show_battery);
                            ui.separator();
                            resident_setting_row(ui,crate::tr!("天气", "Weather"),crate::tr!("天气图标和温度，点击打开天气页", "Show a weather icon and temperature. Click to open Weather."),
                                self.module_on(crate::app::WEATHER_PAGE),&mut self.settings.show_weather);
                            ui.separator();
                            resident_setting_row(ui,crate::tr!("无线设备电量", "Wireless Battery Levels"),
                                crate::tr!("收起时显示耳机、鼠标等设备的电量，最多两台。台式机也可用",
                                    "When collapsed, show battery levels for up to two devices, such as headphones or a mouse. Works on desktops."),
                                self.module_on(crate::app::BLUETOOTH_PAGE),&mut self.settings.show_bluetooth);
                            ui.separator();
                            ui.add_enabled_ui(self.module_on(crate::app::PERFORMANCE_PAGE),|ui|setting_row(ui,crate::tr!("系统性能", "Performance"),crate::tr!("点击常驻指标打开性能页", "Click a metric to open Performance"),&mut self.settings.show_performance));
                            ui.separator();
                            let before=self.quota.config.compact;
                            resident_setting_row(ui,crate::tr!("AI 额度", "AI Usage"),crate::tr!("常驻账号，WorkBuddy 积分在前，DeepSeek 余额在最后", "Show pinned accounts, with WorkBuddy first and DeepSeek last"),
                                self.module_on(crate::app::QUOTA_PAGE),&mut self.quota.config.compact);
                            if before!=self.quota.config.compact {self.quota.config.save();}
                        });
                        settings_label(ui,crate::tr!("功能页面", "Feature Pages"));
                        settings_card(ui,|ui|{
                            #[cfg(feature = "sdk-js")]
                            if self.plugins.page_shortcut_settings(ui,&mut self.settings.show_page_shortcuts,&mut self.settings.hide_page_arrows) {
                                ui.separator();
                            }
                            let descriptions=[crate::tr!("播放控制与同步歌词", "Playback controls and synced lyrics"),crate::tr!("番茄钟与休息计时", "Pomodoro and break timers"),crate::tr!("喝水与久坐提醒", "Hydration and stand-up alerts"),crate::tr!("临时收纳文件位置", "Temporarily hold files"),crate::tr!("任务清单与到期提醒", "Task lists and due alerts"),crate::tr!("邮件摘要与验证码", "Mail summaries and verification codes"),crate::tr!("Agent 剩余额度和账号切换", "Remaining AI usage and account switching"),crate::tr!("月历、邮件邀请与工作日程", "Calendar, email invitations, and work events"),crate::tr!("当地天气与七日预报", "Local weather and a seven-day forecast"),crate::tr!("处理器、显卡、内存、网络与磁盘", "CPU, GPU, memory, network, and disk"),crate::tr!("蓝牙设备连接状态与多来源电量", "Bluetooth connection status and battery levels"),crate::tr!("图片处理、后台任务与系统控制", "Image tools, background tasks, and system controls")];
                            settings_hint(ui,crate::tr!("拖动左侧手柄或点击上下箭头调整岛上顺序。关闭后暂停后台运行，保留已有数据。选择「关闭并隐藏」可从设置左栏收起入口，合并入口需隐藏组内所有功能。", "Drag the handles or use the arrows to reorder pages. Turning a feature off pauses it and keeps its data. To hide a group from the sidebar, hide all its features."));
                            use crate::model::OrderedPage;
                            #[derive(Clone)]
                            struct PageDrag(egui::Id);
                            #[cfg(feature = "sdk-js")]
                            let plugins: Vec<_> = self.plugins.independent_status_page_preferences()
                                .filter(|(_, _, enabled, _)| *enabled)
                                .map(|(id, _, _, _)| id.to_owned()).collect();
                            #[cfg(not(feature = "sdk-js"))]
                            let plugins: Vec<String> = Vec::new();
                            let builtin = self.settings.page_order;
                            let saved_plugins = self.settings.plugin_page_order.clone();
                            let mut order: Vec<_> = crate::model::ordered_pages(&builtin, &saved_plugins, plugins.iter().map(String::as_str)).collect();
                            let rows: Vec<_> = order.iter().copied().enumerate().filter(|(_, page)| match page {
                                OrderedPage::Builtin(page) => crate::app::page_available(*page),
                                OrderedPage::Plugin(id) => plugins.iter().any(|installed| installed == id),
                            }).collect();
                            let drag_index = |payload: &PageDrag| rows.iter().find_map(|(index, page)| {
                                (egui::Id::new(page) == payload.0).then_some(*index)
                            });
                            let mut movement=None;
                            let mut jump=None;
                            let row_w=ui.available_width();
                            for (row_index, &(index, page)) in rows.iter().enumerate() {
                                if row_index > 0 {ui.separator();}
                                let row=ui.push_id(("page-order",page),|ui|ui.horizontal(|ui|{
                                    ui.set_max_width(row_w);
                                    let (rect,handle)=ui.allocate_exact_size(egui::vec2(20.0,40.0),egui::Sense::drag());
                                    for x in [-3.0,3.0] {for y in [-6.0,0.0,6.0] {
                                        ui.painter().circle_filled(rect.center()+egui::vec2(x,y),1.4,settings_color(ctx,Color32::from_gray(155),Color32::from_gray(100)));
                                    }}
                                    handle.on_hover_cursor(egui::CursorIcon::Grab).dnd_set_drag_payload(PageDrag(egui::Id::new(page)));
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 0.0;
                                        if ui.add_enabled(row_index > 0, egui::Button::new("↑").small().frame(false)).on_hover_text(crate::tr!("上移", "Move Up")).clicked() {
                                            movement = Some((index, rows[row_index-1].0));
                                        }
                                        if ui.add_enabled(row_index + 1 < rows.len(), egui::Button::new("↓").small().frame(false)).on_hover_text(crate::tr!("下移", "Move Down")).clicked() {
                                            movement = Some((index, rows[row_index+1].0));
                                        }
                                    });
                                    match page {
                                        OrderedPage::Builtin(page) => {
                                            let mut visible=self.settings.visible_pages[page];
                                            let hidden=self.settings.hidden_settings_pages[page];
                                            let can_disable=!visible || self.settings.visible_pages.iter().filter(|enabled|**enabled).count()>1;
                                            let jump_w=if crate::locale::is_english() {68.0} else {58.0};
                                            let text_w=ui.available_width()-jump_w-SETTINGS_SWITCH_W-PAGE_VISIBILITY_ACTION_WIDTH-3.0*ui.spacing().item_spacing.x;
                                            setting_row_text(ui,self.navigation_page_name(page),descriptions[page],text_w);
                                            ui.add_enabled_ui(can_disable,|ui|switch(ui,&mut visible));
                                            let change_hidden=page_visibility_action(ui,visible,hidden,can_disable);
                                            if ui.add_sized([jump_w,26.0],egui::Button::new(egui::RichText::new(crate::tr!("设置 ›", "Settings ›")).size(12.0)).frame(false)).on_hover_text(crate::tr!("打开「{}」设置", "Open {} settings"; self.navigation_page_name(page))).clicked(){jump=Some(crate::app::PAGE_SETTINGS_TABS[page]);}
                                            if change_hidden {
                                                self.set_page_settings_hidden(page,!hidden);
                                            } else if visible!=self.settings.visible_pages[page] {
                                                self.set_page_visible(page,visible);
                                                ctx.request_repaint();
                                            }
                                        }
                                        OrderedPage::Plugin(_id) => {
                                            #[cfg(feature="sdk-js")]
                                            if let Some(route) = self.plugins.status_page_settings(ui, _id) {
                                                self.apply_settings_navigation(route);
                                            }
                                        }
                                    }
                                })).inner.response;
                                if let Some(from) = row.dnd_hover_payload::<PageDrag>()
                                    .and_then(|payload| drag_index(&payload)).filter(|from| *from != index)
                                {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                    let y = if from < index { row.rect.bottom() } else { row.rect.top() };
                                    ui.painter().line_segment([egui::pos2(row.rect.left(),y),egui::pos2(row.rect.right(),y)],egui::Stroke::new(2.0,Color32::from_rgb(70,150,255)));
                                }
                                if let Some(from) = row.dnd_release_payload::<PageDrag>().and_then(|payload| drag_index(&payload)) {
                                    movement = Some((from, index));
                                }
                            }
                            if egui::DragAndDrop::has_payload_of_type::<PageDrag>(ctx) {
                                let clip = ui.clip_rect();
                                if let Some(pointer) = ctx.pointer_hover_pos().filter(|pos| clip.contains(*pos)) {
                                    let edge = 26.0;
                                    let up = (clip.top() + edge - pointer.y).max(0.0);
                                    let down = (pointer.y - clip.bottom() + edge).max(0.0);
                                    let delta = (up - down) * 14.0 * ctx.input(|i| i.stable_dt.min(1.0 / 30.0));
                                    if delta != 0.0 {
                                        ui.scroll_with_delta_animation(egui::vec2(0.0, delta), egui::style::ScrollAnimation::none());
                                        ctx.request_repaint();
                                    }
                                }
                            }
                            if let Some(tab)=jump {self.settings_tab=tab;}
                            if let Some((from, to)) = movement.filter(|(from, to)| from != to) {
                                if from < to { order[from..=to].rotate_left(1); }
                                else { order[to..=from].rotate_right(1); }
                                self.settings.plugin_page_order.clear();
                                let mut slot = 0;
                                for page in order {
                                    match page {
                                        OrderedPage::Builtin(page) => {
                                            self.settings.page_order[slot] = page;
                                            slot += 1;
                                        }
                                        OrderedPage::Plugin(id) => self.settings.plugin_page_order.push((id.to_owned(), slot)),
                                    }
                                }
                                ctx.request_repaint();
                                ctx.request_repaint_of(egui::ViewportId::ROOT);
                            }
                            if self.settings.visible_pages.iter().filter(|enabled|**enabled).count()==1 {
                                ui.add_space(5.0);
                                ui.label(egui::RichText::new(crate::tr!("至少保留一个页面。", "Keep at least one page.")).size(11.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            }
                        });
                    }
                    0=>{
                        settings_card(ui,|ui|{
                            use crate::locale::Language;
                            settings_control_row_right(ui,crate::tr!("界面语言", "Language"),|ui|{
                                let languages=[(Language::Chinese,"简体中文"),(Language::English,"English")];
                                if settings_segmented(ui,&mut self.settings.language,&languages,74.0) {
                                    crate::locale::set(self.settings.language);
                                    ctx.request_repaint();
                                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                                }
                            });
                        });
                        settings_label(ui,crate::tr!("设置页外观", "Settings Appearance"));
                        settings_card(ui,|ui|{
                            use crate::settings_theme::SettingsTheme;
                            settings_control_row_right(ui,crate::tr!("主题", "Theme"),|ui|{
                                if settings_segmented(ui,&mut self.settings.settings_theme,&[(SettingsTheme::System,crate::tr!("跟随系统", "System")),(SettingsTheme::Light,crate::tr!("浅色", "Light")),(SettingsTheme::Dark,crate::tr!("深色", "Dark"))],52.0) {ctx.request_repaint();}
                            });
                            settings_hint(ui,crate::tr!("仅影响设置页，岛的外观保持不变。", "Applies to the settings window."));
                        });
                        settings_label(ui,crate::tr!("时间日期格式", "Date & Time"));
                        settings_card(ui,|ui|{
                            settings_control_row_right(ui,crate::tr!("时间制式", "Time Format"),|ui|{settings_segmented(ui,&mut self.settings.clock_12h,&[(false,crate::tr!("24 小时", "24-hour")),(true,crate::tr!("12 小时", "12-hour"))],72.0);});
                            settings_control_row_right(ui,crate::tr!("时段文字", "Time of Day"),|ui|{settings_segmented(ui,&mut self.settings.clock_period,&[(0,crate::tr!("不显示", "Hidden")),(1,crate::tr!("上午 / 下午", "AM / PM")),(2,crate::tr!("详细时段", "Detailed"))],72.0);});
                            if self.settings.clock_period==2 {settings_hint(ui,crate::tr!("详细时段：凌晨、上午、中午、下午、傍晚、晚上", "Detailed labels include early morning, morning, noon, afternoon, evening, and night."));}
                            ui.separator();
                            setting_row(ui,crate::tr!("显示秒数", "Show Seconds"),crate::tr!("时间显示为 14:32:08", "Show time as 14:32:08"),&mut self.settings.clock_seconds);
                            ui.separator();
                            let mut date_modes=|ui:&mut egui::Ui|{
                                use crate::model::ResidentDate;
                                let modes=[
                                    (ResidentDate::Off,crate::tr!("关闭", "Off")),
                                    (ResidentDate::LunarOnly,crate::tr!("仅农历", "Lunar Only")),
                                    (ResidentDate::Gregorian,crate::tr!("仅公历", "Gregorian Only")),
                                    (ResidentDate::Lunar,crate::tr!("公历＋农历", "Both")),
                                ];
                                if settings_segmented(ui,&mut self.settings.resident_date,&modes,52.0) {
                                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                                }
                            };
                            if ui.available_width()<360.0 {
                                ui.label(crate::tr!("日期常驻", "Show Date"));
                                date_modes(ui);
                            } else {
                                settings_control_row_right(ui,crate::tr!("日期常驻", "Show Date"),date_modes);
                            }
                        });
                        settings_label(ui,crate::tr!("启动", "Startup"));
                        settings_card(ui,|ui|{
                            use crate::model::AutostartState;
                            let enabled=autostart==AutostartState::On;
                            let mut a=enabled;
                            let hint=if autostart==AutostartState::DisabledByWindows {
                                crate::tr!("Windows 已禁用此启动项。点击开关前往系统设置。", "Windows has disabled this startup entry. Use the switch to open Windows Settings.")
                            }else{""};
                            setting_row(ui,crate::tr!("开机启动", "Start with Windows"),hint,&mut a);
                            if a!=enabled{self.pending.push(Cmd::SetAutostart(a));}
                            ui.separator();
                            setting_row(ui,crate::tr!("全屏时隐藏", "Hide in Full Screen"),crate::tr!("全屏时自动隐藏岛仔", "Hide Daozai during full-screen activity."),&mut self.settings.hide_fullscreen);
                            ui.separator();
                            #[cfg(windows)]
                            let supported = crate::native::Window::capture_exclusion_supported();
                            #[cfg(not(windows))]
                            let supported = false;
                            #[cfg(all(windows,feature="sdk-material"))]
                            let material_forced = self.material_capture_forced;
                            #[cfg(not(all(windows,feature="sdk-material")))]
                            let material_forced = false;
                            let mut enabled = self.settings.exclude_from_capture || material_forced;
                            ui.add_enabled_ui(supported && !material_forced, |ui| {
                                setting_row(ui, crate::tr!("在截图和录屏中隐藏岛仔", "Hide Daozai from Screen Capture"), crate::tr!("桌面上照常显示，支持的截图和录屏工具会略过岛仔。", "Keep Daozai on your desktop while hiding it from supported capture tools."), &mut enabled);
                            });
                            if material_forced {
                                settings_hint(ui,crate::tr!("材质生效时需隐藏岛仔自身，才能读取它背后的画面。停用材质后恢复原设置。", "The material needs a capture of the desktop behind Daozai. Turning it off restores your original setting."));
                            } else if enabled != self.settings.exclude_from_capture {
                                self.capture_exclusion_request = Some(enabled);
                                self.capture_exclusion_error = None;
                            }
                            let error = self.capture_exclusion_error.as_deref()
                                .or((!supported).then_some(crate::tr!("当前系统不支持在截图和录屏中隐藏岛仔。", "This version of Windows cannot hide Daozai from screen capture.")));
                            if let Some(error) = error {
                                ui.add(egui::Label::new(egui::RichText::new(error).size(11.5)
                                    .color(settings_color(ctx, Color32::from_rgb(238,181,91), Color32::from_rgb(139,88,12)))).wrap());
                            }
                        });
                        self.avoidance.settings(ui,&mut self.settings);
                        ui.add_space(8.0);
                        settings_card(ui,|ui|{
                            settings_advanced(ui,"settings-general-advanced",|ui|{
                                let before=self.settings.render_compat;
                                setting_row(ui,crate::tr!("兼容渲染（Direct3D 12）", "Compatibility Rendering (Direct3D 12)"),crate::tr!("出现黑框、闪烁或打开设置后崩溃时开启；切换后重启岛仔生效", "Enable if you see black borders, flicker, or crashes when opening settings. Restart Daozai to apply."),&mut self.settings.render_compat);
                                // 手动关闭后不再显示自动切换的原因；再次开启视为手动开启。
                                if before!=self.settings.render_compat {self.settings.render_compat_reason.clear();crate::renderer::clear_vulkan_preference();}
                                if !self.settings.render_compat_reason.is_empty() {settings_hint(ui,&self.settings.render_compat_reason);}
                            });
                            // 待重启的提示不折叠，收起「高级」也能看到。
                            if self.settings.render_compat!=self.render_compat_running {
                                ui.horizontal(|ui|{
                                    ui.label(egui::RichText::new(crate::tr!("兼容渲染重启岛仔后生效", "Restart Daozai to apply compatibility rendering.")).size(12.0).color(Color32::from_rgb(230,150,40)));
                                    if ui.button(crate::tr!("立即重启", "Restart Now")).clicked(){self.pending.push(Cmd::RestartApp);}
                                });
                            }
                        });
                    }
                    SETTINGS_TAB_APPEARANCE=>{
                        settings_label(ui,crate::tr!("灵动交互", "Island Interaction"));
                        settings_card(ui,|ui|{
                            use crate::island_interaction::OpenMode;
                            ui.label(crate::tr!("展开方式", "Open mode"));
                            let mut mode=self.interaction.config.mode;
                            let modes:Vec<_>=OpenMode::ALL.iter().map(|mode|(*mode,mode.label())).collect();
                            if settings_segmented(ui,&mut mode,&modes,64.0) {
                                self.interaction.set_mode(mode,self.open);
                                ctx.request_repaint_of(egui::ViewportId::ROOT);
                            }
                            settings_hint(ui,match mode {
                                OpenMode::Hover=>crate::tr!("鼠标停留后展开，移开后收起。", "Pause the pointer over the island to open it; move away to close."),
                                OpenMode::Click=>crate::tr!("点击岛旁的“展开”，鼠标路过时不展开。", "Click Open beside the island. Passing over it keeps it closed."),
                                OpenMode::Always=>crate::tr!("持续显示面板；需要时可暂时暂停展开。", "Keep the panel visible. Pause opening whenever you need a break."),
                            });
                            ui.horizontal_wrapped(|ui|{
                                ui.label(if self.interaction.paused {crate::tr!("当前已暂停", "Opening paused")}else{crate::tr!("按所选方式展开", "Using selected mode")});
                                let paused=self.interaction.paused;
                                if ui.button(if paused {crate::tr!("恢复展开", "Resume opening")}else{crate::tr!("暂停展开", "Pause opening")}).clicked() {
                                    if paused {
                                        self.hover_lock=false;
                                        self.show_page(self.page());
                                    } else {
                                        self.collapse_for_capture();
                                        self.interaction.pause();
                                    }
                                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                                }
                            });
                            settings_advanced(ui,"island-interaction-effects",|ui|{
                                let before=(self.interaction.config.liquid_drag,self.interaction.config.press_feedback);
                                setting_row(ui,crate::tr!("液态拖动", "Liquid drag"),crate::tr!("贴边拖动时显示液桥与断滴反馈", "Show a liquid bridge and droplets while dragging from an edge"),&mut self.interaction.config.liquid_drag);
                                ui.separator();
                                setting_row(ui,crate::tr!("表情按压反馈", "Press feedback"),crate::tr!("按下岛上表情时显示反馈", "Animate the island character when pressed"),&mut self.interaction.config.press_feedback);
                                if before!=(self.interaction.config.liquid_drag,self.interaction.config.press_feedback) {
                                    self.interaction.save();
                                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                                }
                            });
                            if !self.interaction.message.is_empty(){settings_hint(ui,&self.interaction.message);}
                        });
                        settings_label(ui,crate::tr!("岛体外观", "Island Appearance"));
                        settings_card(ui,|ui|{
                            use crate::model::{self as model,Skin};
                            #[cfg(feature="sdk-js")]
                            let plugin_picker=self.plugins.appearance_picker(ui,crate::sdk_spike::local::appearance_assets::Kind::Skin,Some(&mut self.settings.skin));
                            #[cfg(not(feature="sdk-js"))]
                            let plugin_picker=false;
                            if !plugin_picker {
                                let skins:Vec<(Skin,&str)>=Skin::ALL.iter().map(|s|(*s,s.label())).collect();
                                settings_control_row_right(ui,crate::tr!("皮肤", "Skin"),|ui|{settings_segmented(ui,&mut self.settings.skin,&skins,64.0);});
                            }
                            settings_hint(ui,self.effective_skin().description());
                            settings_control_row_right(ui,crate::tr!("页面颜色", "Page Color"),|ui|{
                                let mut color=self.settings.page_color.unwrap_or_else(||{
                                    let fill=self.preview_fill();let [r,g,b,_]=fill.to_srgba_unmultiplied();[r,g,b]
                                });
                                let changed=ui.color_edit_button_srgb(&mut color).changed();
                                if changed {self.settings.page_color=Some(color);ctx.request_repaint();}
                            });
                            settings_control_row_right(ui,crate::tr!("强调颜色", "Accent Color"),|ui|{
                                let mut color=self.settings.accent_color.unwrap_or([10,132,255]);
                                if ui.color_edit_button_srgb(&mut color).changed(){self.settings.accent_color=Some(color);ctx.request_repaint();}
                            });
                            if self.effective_skin().is_glass() {
                                settings_control_row_right(ui,crate::tr!("不透明度", "Opacity"),|ui|{
                                    ui.spacing_mut().slider_width=140.0;
                                    ui.add(egui::Slider::new(&mut self.settings.glass_opacity,10..=95).suffix("%"));
                                });
                                settings_hint(ui,crate::tr!("默认半透明磨砂玻璃；文字不清晰时会自动加深底色。", "Translucent frosted glass by default. The background adjusts to keep text readable."));
                            }
                            if ui.button(crate::tr!("恢复默认外观", "Reset Appearance")).clicked(){
                                self.settings.skin=Skin::GlassDark;self.settings.glass_blur=true;
                                self.settings.page_color=None;self.settings.accent_color=None;self.settings.glass_opacity=55;
                                #[cfg(feature="sdk-js")]
                                let _=self.plugins.select_appearance(crate::sdk_spike::local::appearance_assets::Kind::Skin,None);
                                ctx.request_repaint();
                            }

                            if self.effective_skin().is_glass() {
                                let mut blur=self.settings.glass_blur;
                                setting_row(ui,crate::tr!("背景模糊", "Background Blur"),crate::tr!("需开启系统“透明效果”；关闭后改为烟熏半透明", "Requires Windows transparency effects. When off, the background is translucent."),&mut blur);
                                self.settings.glass_blur=blur;
                            }
                            #[cfg(all(windows,feature="sdk-js",feature="sdk-material"))]
                            {
                                let active=self.material_active_id.as_deref().filter(|_| self.material_capture_forced);
                                if self.plugins.material_settings(ui,active,self.settings.render_compat) {
                                    self.settings.render_compat=true;
                                    self.settings.render_compat_reason.clear();
                                    self.pending.push(Cmd::RestartApp);
                                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                                }
                            }
                            #[cfg(feature="sdk-js")]
                            self.plugins.appearance_picker(ui,crate::sdk_spike::local::appearance_assets::Kind::Icon,None);
                            ui.separator();
                            let shapes:Vec<(model::IslandShape,&str)>=model::IslandShape::ALL.iter().map(|s|(*s,s.label())).collect();
                            settings_control_row_right(ui,crate::tr!("形状", "Shape"),|ui|{settings_segmented(ui,&mut self.settings.island_shape,&shapes,64.0);});
                            settings_hint(ui,self.settings.island_shape.description());
                            ui.separator();
                            settings_control_row(ui,crate::tr!("大小", "Size"),56.0,|ui|{
                                ui.horizontal_wrapped(|ui|{
                                    // 给百分比和恢复按钮留出空间，宽窗口仍使用原来的轨道长度。
                                    ui.spacing_mut().slider_width=(ui.available_width()-150.0).clamp(64.0,180.0);
                                    island_size_slider(ui,&mut self.settings.island_size);
                                    if ui.add_enabled(self.settings.island_size!=100,egui::Button::new(crate::tr!("恢复默认", "Reset"))).clicked(){self.settings.island_size=100;}
                                }).response
                            });
                            settings_hint(ui,crate::tr!("只影响岛体，放大后文字和图标依旧清晰。", "Resize the island while keeping its text and icons sharp."));
                        });
                        settings_label(ui,crate::tr!("岛体显示", "Island Display"));
                        settings_card(ui,|ui|{
                            let mut minimal=self.settings.minimal;
                            setting_row(ui,crate::tr!("极简刘海", "Minimal Mode"),crate::tr!("收起时显示一条细线", "Show a thin line when collapsed"),&mut minimal);
                            if minimal!=self.settings.minimal {self.set_minimal(minimal);}
                            ui.separator();
                            let mut pet=self.settings.pet;
                            setting_row(ui,crate::tr!("岛仔吉祥物", "Daozai Mascot"),crate::tr!("收起时常驻，播放音乐时一起唱歌", "Show the mascot when collapsed and animate it during music playback"),&mut pet);
                            if pet!=self.settings.pet {self.set_pet(pet);}
                            #[cfg(feature="sdk-js")]
                            {
                                use crate::sdk_spike::local::appearance_assets::Kind;
                                self.plugins.appearance_picker(ui, Kind::PetBody, None);
                                if self.plugins.appearance_id(Kind::PetBody).is_none() {
                                    self.plugins.appearance_picker(ui, Kind::Pet, None);
                                }
                            }
                            settings_advanced(ui,"settings-appearance-advanced",|ui|{
                                setting_row(ui,crate::tr!("OLED 像素偏移", "OLED Pixel Shift"),crate::tr!("防止 OLED 屏幕烧屏：收起静止时让岛体缓慢移动几个像素，不改动你保存的位置", "Move the collapsed island a few pixels to reduce OLED burn-in. Your saved position is preserved."),&mut self.settings.oled_shift);
                            });
                        });
                    }
                    SETTINGS_TAB_POSITION=>{
                        settings_card(ui,|ui|{
                            let selected=self.displays.iter().find(|d|d.id==self.settings.display_id);
                            let label=if self.settings.display_id.is_empty(){crate::tr!("跟随主屏", "Primary Display")}else{selected.map_or(crate::tr!("所选屏幕未连接", "Display disconnected"),|d|d.label.as_str())};
                            settings_control_row(ui,crate::tr!("显示屏", "Display"),56.0,|ui|{
                                egui::ComboBox::from_id_salt("island-display").selected_text(label).width(ui.available_width().min(300.0)).truncate().show_ui(ui,|ui|{
                                    ui.selectable_value(&mut self.settings.display_id,String::new(),crate::tr!("跟随主屏", "Primary Display"));
                                    for display in &self.displays {ui.selectable_value(&mut self.settings.display_id,display.id.clone(),&display.label);}
                                }).response
                            });
                            // 只在所选屏幕断开时说明，平时不占位置。
                            if !self.settings.display_id.is_empty()&&selected.is_none(){settings_hint(ui,crate::tr!("暂时显示在主屏，重新连接所选屏幕后自动恢复。", "Using the primary display until the selected display reconnects."));}
                            ui.separator();
                            // 停靠边缘：上下为横向；左右为竖向排列，展开面板从边缘滑出。
                            let docks:Vec<(crate::model::Dock,&str)>=crate::model::Dock::ALL.iter().map(|d|(*d,d.label())).collect();
                            settings_control_row_right(ui,crate::tr!("停靠", "Dock"),|ui|{
                                // 换边后偏移的含义变了（水平 ↔ 上下），回到居中。
                                if settings_segmented(ui,&mut self.settings.dock,&docks,64.0) {self.settings.island_offset=0;}
                            });
                            if self.settings.dock.is_side() {settings_hint(ui,crate::tr!("左右停靠时竖向排列；吉祥物和岛上歌词在顶部或底部停靠时显示。", "Side docking uses a vertical layout. Dock at the top or bottom for the mascot and lyrics."));}
                            let side=self.settings.dock.is_side();
                            settings_control_row(ui,if side{crate::tr!("上下位置", "Vertical")}else{crate::tr!("水平位置", "Horizontal")},56.0,|ui|{
                                ui.horizontal_wrapped(|ui|{
                                    let limit=crate::model::ISLAND_OFFSET_MAX;
                                    let offset=&mut self.settings.island_offset;
                                    let (less,more,less_tip,more_tip)=if side{("↑","↓",crate::tr!("向上微调", "Move Up"),crate::tr!("向下微调", "Move Down"))}else{("←","→",crate::tr!("向左微调", "Move Left"),crate::tr!("向右微调", "Move Right"))};
                                    if ui.add_enabled(*offset>-limit,egui::Button::new(less).min_size(egui::vec2(26.0,22.0))).on_hover_text(less_tip).clicked(){*offset=(*offset-5).max(-limit);}
                                    // 左侧微调按钮已占位，剩余宽度还要容纳右侧微调和恢复居中。
                                    ui.spacing_mut().slider_width=(ui.available_size_before_wrap().x-134.0).clamp(64.0,150.0);
                                    ui.add(egui::Slider::new(&mut *offset,-limit..=limit).show_value(false));
                                    if ui.add_enabled(*offset<limit,egui::Button::new(more).min_size(egui::vec2(26.0,22.0))).on_hover_text(more_tip).clicked(){*offset=(*offset+5).min(limit);}
                                    if ui.add_enabled(*offset!=0,egui::Button::new(crate::tr!("恢复居中", "Center"))).clicked(){*offset=0;}
                                }).response
                            });
                            let offset=self.settings.island_offset;
                            let (less,more)=if side{(crate::tr!("偏上", "Up"),crate::tr!("偏下", "Down"))}else{(crate::tr!("偏左", "Left"),crate::tr!("偏右", "Right"))};
                            let position=match offset {0=>crate::tr!("居中", "Centered").to_string(),o if o<0=>format!("{less} {}%",-o),o=>format!("{more} {o}%")};
                            settings_hint(ui,&crate::tr!("当前：{position}。也可以展开后按住日期时间直接拖动。", "Position: {position}. Drag the date and time in the expanded view to move the island.";));
                            ui.separator();
                            setting_row(ui,crate::tr!("顶栏适配", "Top Bar"),crate::tr!("顶部有菜单栏或任务栏时使用", "Use when a menu bar or taskbar is docked at the top"),&mut self.settings.avoid_top_bar);
                            if self.settings.avoid_top_bar {
                                settings_control_row_right(ui,crate::tr!("显示方式", "Placement"),|ui|{
                                    settings_segmented(ui,&mut self.settings.top_bar_on_top,&[(false,crate::tr!("避开顶栏", "Below Top Bar")),(true,crate::tr!("岛仔置顶", "Above Top Bar"))],90.0);
                                });
                                if self.settings.top_bar_on_top {
                                    settings_hint(ui,crate::tr!("岛体显示在顶栏上方。", "The island appears above the top bar."));
                                } else {
                                    let reserved=crate::display_layout::selected(&self.displays,&self.settings.display_id).map_or(0,|d|{
                                        let b=crate::display_layout::placement_bounds(d,true);(b.top-d.bounds.top).max(0)
                                    });
                                    settings_hint(ui,&if reserved>0 {crate::tr!("已检测到顶栏，岛体下移 {reserved} 像素。", "Top bar detected. The island moved down {reserved} pixels.";)}else{crate::tr!("未检测到顶栏；没有向系统登记的顶栏可尝试“岛仔置顶”。", "No top bar detected. Choose Above Top Bar for bars Windows does not detect.").to_string()});
                                }
                            }
                        });
                    }
                    1=>{
                        let on=self.settings_feature_header(ui,crate::app::MUSIC_PAGE,crate::tr!("播放控制与同步歌词", "Playback controls and synced lyrics"),|_,_|{});
                        ui.add_enabled_ui(on,|ui|{
                            settings_label(ui,crate::tr!("播放界面", "Playback appearance"));
                            settings_card(ui,|ui|{
                                setting_row(ui,crate::tr!("专辑封面取色", "Album cover colors"),crate::tr!("从系统封面提取柔和卡片底色；无封面时使用中性色，不改变主题与歌词样式", "Tint music cards from system artwork. Missing covers stay neutral; your theme and lyric styling are preserved."),&mut self.settings.music_cover_tint);
                            });
                            settings_label(ui,crate::tr!("歌词", "Lyrics"));
                            settings_card(ui,|ui|{
                                setting_row(ui,crate::tr!("岛上歌词", "Lyrics on the Island"),crate::tr!("播放时收起的岛显示当前句，其他常驻图标暂时隐藏；无同步歌词时显示封面和歌名", "Show the current lyric while collapsed, or show artwork and the track title when synced lyrics are unavailable."),&mut self.settings.island_lyrics);
                                ui.separator();
                                setting_row(ui,crate::tr!("展开时显示歌词", "Lyrics in Expanded View"),crate::tr!("在播放器右侧同步滚动", "Scroll synced lyrics beside playback controls"),&mut self.settings.lyrics_enabled);
                                self.show_lyrics=self.settings.lyrics_enabled;
                                #[cfg(feature="sdk-js")]
                                {
                                    self.plugins.appearance_picker(ui,crate::sdk_spike::local::appearance_assets::Kind::Lyrics,None);
                                    if self.plugins.lyrics_surface(true).is_some() {
                                        if crate::sdk_spike::local::plugin_setting_switch_row(ui,"island-lyric-style",
                                            crate::tr!("岛上歌词样式","Island lyric styling"),
                                            crate::tr!("收起时使用所选插件样式","Use the selected plugin style when collapsed"),self.settings.island_lyric_style,true) {
                                            self.settings.island_lyric_style=!self.settings.island_lyric_style;
                                        }
                                    }
                                    if self.plugins.lyrics_surface(false).is_some() {
                                        if crate::sdk_spike::local::plugin_setting_switch_row(ui,"expanded-lyric-style",
                                            crate::tr!("展开页歌词样式","Expanded lyric styling"),
                                            crate::tr!("展开时使用所选插件样式","Use the selected plugin style in the expanded view"),self.settings.expanded_lyric_style,true) {
                                            self.settings.expanded_lyric_style=!self.settings.expanded_lyric_style;
                                        }
                                    }
                                }
                                ui.separator();
                                let mut advance=-self.settings.lyric_delay_ms as f64/1000.0;
                                if setting_number(ui,crate::tr!("时间偏移", "Timing Offset"),&mut advance,-5.0,5.0,crate::tr!(" 秒", " sec"),0.1){self.settings.lyric_delay_ms=(-advance*1000.0).round()as i32;}
                                settings_hint(ui,crate::tr!("歌词和歌声对不上时调整：正数提前，负数延后；默认提前 0.35 秒。", "Use positive values to show lyrics sooner and negative values to delay them. Default: 0.35 seconds sooner."));
                            });
                            settings_label(ui,crate::tr!("Windows 11 任务栏模式", "Windows 11 taskbar mode"));
                            settings_card(ui,|ui|{
                                setting_row(ui,crate::tr!("任务栏音乐", "Taskbar music"),crate::tr!("在岛所在屏幕的任务栏空白显示摘要，悬停播控、点击查看详情；保留原四边岛体", "Show music in free taskbar space on the island's display. Hover for controls or click for details; keep the existing island."),&mut self.settings.taskbar_music);
                                if self.settings.taskbar_music {
                                    settings_control_row_right(ui,crate::tr!("显示内容", "Content"),|ui|{
                                        settings_segmented(ui,&mut self.settings.taskbar_lyrics,&[(true,crate::tr!("歌词优先", "Prefer lyrics")),(false,crate::tr!("音乐摘要", "Track summary"))],98.0);
                                    });
                                    settings_hint(ui,self.taskbar_status_hint());
                                    settings_hint(ui,crate::tr!("空间不足、任务栏收起、锁屏或全屏隐藏时暂时收起；不改变系统任务栏布局。", "Hides when space is unavailable, the taskbar retracts, the screen locks or fullscreen hiding applies. System taskbar layout stays under Windows control."));
                                }
                            });
                        });
                    }
                    4=>{
                        let on=self.settings_feature_header(ui,crate::app::TODO_PAGE,crate::tr!("任务清单与到期提醒", "Task lists and due alerts"),|_,_|{});
                        let _=on;
                        #[cfg(feature="sdk-js")] self.plugins.settings(ui,"tasks",on);
                        ui.add_space(12.0);
                        let on=self.settings_feature_header(ui,crate::app::SHELF_PAGE,crate::tr!("临时收纳文件与剪贴板", "Temporary file shelf and clipboard"),|_,_|{});
                        ui.add_enabled_ui(on,|ui|{
                            settings_card(ui,|ui|{
                                ui.label(egui::RichText::new(crate::tr!("当前 {} 项 · 移除条目不会删除原文件", "Items: {} · Removing an item keeps the original file";self.shelf.items.len())).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                                ui.separator();
                                setting_row(ui,crate::tr!("记录剪贴板", "Clipboard History"),crate::tr!("在置物架的「剪贴板」里查看最近复制的文字，点一下再次复制", "View and re-copy recent text in the Shelf's Clipboard tab"),&mut self.settings.clipboard_history);
                                settings_hint(ui,&crate::tr!("本机保存最近 {} 条；密码管理器标记为敏感的内容不会记录。", "Keep the last {} entries on this PC. Items marked as sensitive by password managers are skipped.";crate::clipboard::MAX_RECENT));
                                if ui.button(crate::tr!("打开剪贴板", "Open Clipboard")).clicked(){self.settings_open=false;self.shelf_tab=1;self.show_page(3);}
                            });
                        });
                    }
                    6=>{
                        let sub=|ui:&mut egui::Ui,title:&str,description:&str,value:&mut bool|{
                            ui.horizontal(|ui|{ui.add_space(22.0);ui.vertical(|ui|setting_row(ui,title,description,value));});
                        };
                        settings_label(ui,crate::tr!("提醒", "Alerts"));
                        settings_card(ui,|ui|{
                            settings_control_row_right(ui,crate::tr!("通知记录", "Records"),|ui|{
                                if ui.button(crate::tr!("查看通知", "Open notifications")).clicked() && self.open_notification_center(){self.settings_open=false;}
                            });
                            let mut dnd=self.notification_dnd();
                            setting_row(ui,crate::tr!("岛内勿扰", "Island Quiet Mode"),crate::tr!("暂停弹窗与提示音，通知仍进入中心；不改 Windows 勿扰", "Pause island popups and sounds; keep notifications here. Windows settings stay unchanged."),&mut dnd);
                            if dnd!=self.notification_dnd(){self.set_notification_dnd(dnd);ctx.request_repaint_of(egui::ViewportId::ROOT);}
                            ui.separator();
                            setting_row(ui,crate::tr!("提醒总开关", "Enable Alerts"),crate::tr!("关闭后待办、日程及聊天软件提醒都不显示", "Show alerts for tasks, calendar, and chat apps"),&mut self.settings.notifications);
                            // 提醒方式由系统通知和提示音两个设置共同决定。
                            ui.separator();
                            ui.add_enabled_ui(self.settings.notifications,|ui|{
                                let mut mode:u8=if !self.settings.system_notify{0}else if self.settings.sound{2}else{1};
                                settings_control_row_right(ui,crate::tr!("提醒方式", "Delivery"),|ui|{settings_segmented(ui,&mut mode,&[(0,crate::tr!("仅岛上", "Island Only")),(1,crate::tr!("加系统通知", "Add Windows")),(2,crate::tr!("系统通知 + 声音", "Windows + Sound"))],96.0);});
                                settings_hint(ui,[crate::tr!("只在岛上提醒，不发送 Windows 系统通知", "Show alerts on the island only"),crate::tr!("同时在 Windows 通知中心留下记录，不响铃", "Also send silent alerts to Windows Notification Center"),crate::tr!("同时发送 Windows 系统通知并播放提示音", "Also send Windows notifications and play a sound")][mode as usize]);
                                self.settings.system_notify=mode>0;
                                self.settings.sound=mode==2;
                            });
                        });
                        settings_label(ui,crate::tr!("系统提示", "System Alerts"));
                        settings_card(ui,|ui|{
                            setting_row(ui,crate::tr!("系统状态", "System Status"),crate::tr!("音量、充电、网络和键盘状态", "Volume, charging, network, and keyboard status"),&mut self.settings.system_hud);
                            ui.add_enabled_ui(self.settings.system_hud,|ui|{
                                sub(ui,crate::tr!("输入法切换提示", "Input Language Alerts"),crate::tr!("切换中英文或输入语言时，在岛上显示短提示", "Show a brief alert on the island when switching input languages"),&mut self.settings.input_language_hud);
                            });
                            ui.separator();
                            setting_row(ui,crate::tr!("蓝牙设备连接", "Bluetooth Connections"),crate::tr!("连接与断开时提醒", "Show alerts when devices connect or disconnect"),&mut self.settings.bluetooth_notifications);
                        });
                        // 聊天软件：一个软件一行、一个开关；附属选项缩进跟在所属软件下面。
                        let master=self.settings.notifications;
                        settings_label(ui,crate::tr!("聊天软件", "Chat Apps"));
                        if !master {
                            ui.label(egui::RichText::new(crate::tr!("提醒总开关已关闭，打开后下面的提醒才会生效", "Turn on alerts to receive notifications from the apps below.")).size(12.0).color(Color32::from_rgb(230,150,40)));
                        }
                        let mut open_connect=false;
                        settings_card(ui,|ui|{
                            ui.add_enabled_ui(master,|ui|{
                                setting_row(ui,crate::tr!("微信", "WeChat"),crate::tr!("根据任务栏闪动提醒，不读取联系人或聊天正文", "Detects taskbar flashes without reading contacts or messages"),&mut self.settings.wechat_notifications);
                                if self.settings.wechat_notifications {
                                    use crate::model::{WechatWakeMethod,WechatWakeShortcut};
                                    ui.horizontal(|ui|{ui.add_space(22.0);ui.vertical(|ui|{
                                        setting_row(ui,crate::tr!("托盘一键唤起", "Open from the Tray"),crate::tr!("微信缩在托盘时，点提醒直接唤起微信", "Click an alert to open WeChat when it is in the system tray"),&mut self.settings.wechat_tray_open);
                                        if !self.settings.wechat_tray_open {return;}
                                        settings_control_row_right(ui,crate::tr!("托盘唤起方式", "Open WeChat"),|ui|{
                                            settings_segmented(ui,&mut self.settings.wechat_wake_method,&[
                                                (WechatWakeMethod::Tray,crate::tr!("系统托盘", "System Tray")),
                                                (WechatWakeMethod::Shortcut,crate::tr!("快捷键优先", "Shortcut First")),
                                            ],72.0);
                                        });
                                        settings_hint(ui,match self.settings.wechat_wake_method {
                                            WechatWakeMethod::Tray=>crate::tr!("适合微信缩进托盘或同时使用多个账号。Windows 可能会展开隐藏图标。", "Use when WeChat is in the tray or multiple accounts are open. Windows may expand hidden tray icons."),
                                            WechatWakeMethod::Shortcut=>crate::tr!("适合微信单开且缩进托盘。点击提醒时模拟一次按键，未能唤起时改用系统托盘。", "Use with one WeChat account in the tray. Clicking an alert tries the shortcut first, then the system tray."),
                                        });
                                        if self.settings.wechat_wake_method==WechatWakeMethod::Shortcut {
                                            wechat_shortcut_control(ui, &mut self.settings.wechat_wake_shortcut);
                                            settings_hint(ui,crate::tr!("先在岛仔录入组合键，再到微信「设置 → 快捷键」，把「显示/隐藏窗口」设成同一组键。如果微信已占用这组键，请在岛仔点「手动输入」。", "Record the shortcut in Daozai first, then set the same keys for Show/Hide Window in WeChat Settings → Shortcuts. If WeChat already uses those keys, choose Enter manually in Daozai."));
                                            if !self.settings.wechat_wake_shortcut.trim().is_empty() && WechatWakeShortcut::parse(&self.settings.wechat_wake_shortcut).is_none() {
                                                ui.add(egui::Label::new(egui::RichText::new(crate::tr!("当前使用系统托盘。组合键需用 Ctrl、Alt 或 Shift 搭配字母、数字、空格或 F1–F12。", "Using the system tray. Use Ctrl, Alt, or Shift with a letter, number, Space, or F1–F12.")).size(11.5).color(Color32::from_rgb(230,150,40))).wrap());
                                            }
                                        }
                                    });});
                                }
                                if master && !self.messenger_status(crate::app::Messenger::Wechat).is_empty(){settings_hint(ui,&self.messenger_status(crate::app::Messenger::Wechat));}
                                ui.separator();
                                setting_row(ui,crate::tr!("企业微信", "WeCom"),"",&mut self.settings.wecom_notifications);
                                setting_row(ui,crate::tr!("飞书", "Feishu"),"",&mut self.settings.feishu_notifications);
                                setting_row(ui,crate::tr!("钉钉", "DingTalk"),"",&mut self.settings.dingtalk_notifications);
                                settings_hint(ui,crate::tr!("企业微信、飞书、钉钉需在客户端开启任务栏闪动；点击提醒打开对应窗口。", "Enable taskbar flashing in WeCom, Feishu, or DingTalk. Click an alert to open its window."));
                                for client in crate::messenger::Messenger::OFFICE {
                                    if client.enabled(&self.settings) && !self.messenger_status(client).is_empty(){settings_hint(ui,&self.messenger_status(client));}
                                }
                                ui.separator();
                                ui.horizontal(|ui|{
                                    ui.vertical(|ui|{
                                        ui.spacing_mut().item_spacing.y=2.0;
                                        ui.label(egui::RichText::new(crate::tr!("QQ 与其他应用", "QQ and Other Apps")).size(13.0).color(settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41))));
                                        ui.label(egui::RichText::new(&self.listener_status).size(11.5).color(settings_color(ctx,Color32::from_gray(175),Color32::from_gray(90))));
                                    });
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                                        if self.settings.read_notifications {
                                            if ui.button(if self.settings.qq_only{crate::tr!("断开 QQ 通知", "Disconnect QQ")}else{crate::tr!("断开系统通知", "Disconnect Windows Notifications")}).clicked(){self.pending.push(Cmd::DisconnectNotifications);}
                                        } else if ui.button(crate::tr!("连接…", "Connect…")).clicked(){open_connect=true;}
                                    });
                                });
                                let preview_before=self.settings.notification_preview;
                                sub(ui,crate::tr!("显示通知正文", "Show Notification Text"),crate::tr!("总开关关闭时所有应用都隐藏正文；开启后可为敏感应用单独隐藏", "When off, all app previews stay hidden. When on, hide previews for individual apps below."),&mut self.settings.notification_preview);
                                if preview_before!=self.settings.notification_preview{self.redact_notification_previews();}
                                // 接收和正文隐私分别控制，展开后每个应用都有明确的两个操作。
                                let before_apps=self.notification_apps.items.clone();
                                let total=self.notification_apps.items.len();
                                if total>0 {
                                    let on_count=self.notification_apps.items.iter().filter(|(_,_,enabled)|*enabled).count();
                                    ui.horizontal(|ui|{ui.add_space(22.0);ui.vertical(|ui|{
                                        egui::CollapsingHeader::new(egui::RichText::new(crate::tr!("应用接收与隐私（已开 {on_count} / 共 {total}）", "App Reception & Privacy ({on_count} of {total} enabled)";)).size(12.5)).id_salt("settings-notification-apps").default_open(false).show(ui,|ui|{
                                            settings_hint(ui,crate::tr!("接收开关与正文隐私互不影响。应用会在收到通知后出现在这里。", "Reception and preview privacy are independent. Apps appear here after sending a notification."));
                                            if !self.settings.notification_preview{
                                                settings_hint(ui,crate::tr!("正文总开关已关闭，当前所有应用都隐藏正文。", "All app previews are currently hidden by the global setting."));
                                            }
                                            for (id,name,was_enabled) in before_apps.iter() {
                                                ui.push_id(("notification-app",id),|ui|{
                                                    ui.horizontal(|ui|{
                                                        let name_width=(ui.available_width()-178.0).max(45.0);
                                                        ui.add_sized([name_width,26.0],egui::Label::new(egui::RichText::new(name).size(12.0)).truncate()).on_hover_text(name);
                                                        let mut enabled=*was_enabled;
                                                        if settings_toggle_chip(ui,if enabled{crate::tr!("接收", "Receive")}else{crate::tr!("不接收", "Off")},enabled).clicked(){
                                                            enabled=!enabled;
                                                            if let Some(item)=self.notification_apps.items.iter_mut().find(|item|item.0==*id){item.2=enabled;}
                                                        }
                                                        let hide=self.notification_apps.hide_preview(id);
                                                        let privacy=if hide{crate::tr!("隐藏正文", "Hide Preview")}else{crate::tr!("跟随全局", "Use Global")};
                                                        if settings_toggle_chip(ui,privacy,hide).on_hover_text(crate::tr!("仅切换此应用的正文隐私，不改变是否接收通知。隐藏后，已有正文也会清除。", "Only changes this app's preview privacy, never reception. Hiding also clears existing preview text.")).clicked(){
                                                            self.set_notification_app_hide_preview(id,!hide);
                                                            ctx.request_repaint_of(egui::ViewportId::ROOT);
                                                        }
                                                    });
                                                });
                                            }
                                        });
                                    });});
                                }
                                if before_apps!=self.notification_apps.items{self.notification_apps.save();}
                            });
                        });
                        let connect_id=egui::Id::new("settings-notify-connect");
                        if open_connect {ctx.data_mut(|d|d.insert_temp(connect_id,true));}
                        if ctx.data(|d|d.get_temp::<bool>(connect_id)).unwrap_or(false) {
                            let mut close=false;
                            let modal=egui::Modal::new(connect_id.with("modal")).frame(settings_modal_frame(ctx)).backdrop_color(Color32::from_black_alpha(110)).show(ctx,|ui|{
                                ui.set_width(360.0);
                                settings_apply_style(ui);if settings_modal_title(ui,crate::tr!("连接 QQ 与其他应用", "Connect QQ and Other Apps")){close=true;}
                                if ui.add_sized([ui.available_width(),30.0],egui::Button::new(crate::tr!("只连接 QQ", "Connect Only QQ"))).clicked(){self.pending.push(Cmd::RequestQqNotifications);close=true;}
                                settings_hint(ui,crate::tr!("QQ 需开启系统通知；新通知在岛上显示约 4.5 秒，默认隐藏正文。", "Enable Windows notifications in QQ. New alerts appear on the island for about 4.5 seconds, with message text hidden by default."));
                                ui.add_space(6.0);
                                if ui.add_sized([ui.available_width(),30.0],egui::Button::new(crate::tr!("连接所有应用通知", "Connect All App Notifications"))).clicked(){self.pending.push(Cmd::RequestNotifications);close=true;}
                                settings_hint(ui,crate::tr!("只接收 Windows 通知中心可见的内容；应用会在收到通知后出现在列表里。", "Only receives notifications shown in Windows Notification Center. Apps appear in the list after sending a notification."));
                                ui.add_space(8.0);
                                if ui.button(crate::tr!("取消", "Cancel")).clicked(){close=true;}
                            });
                            if close || modal.should_close() {ctx.data_mut(|d|d.remove::<bool>(connect_id));}
                        }
                        #[cfg(windows)]
                        self.plugin_notice_settings(ui);
                    }
                    7=>{
                        let mut add_mail=false;
                        let on=self.settings_feature_header(ui,crate::app::MAIL_PAGE,crate::tr!("新邮件提醒与验证码；岛上歌词模式显示右侧图标", "Mail and verification code alerts, with an icon next to island lyrics"),|_,_|{});
                        ui.add_enabled_ui(on,|ui|{
                        settings_label(ui,crate::tr!("设置", "Settings"));
                        settings_card(ui,|ui|{
                            setting_row(ui,crate::tr!("仅提醒验证码邮件", "Only Alert for Verification Codes"),crate::tr!("所有邮箱共用。其他邮件静默收进列表，可随时查看。", "Applies to all accounts. Other mail still appears in the inbox."),&mut self.settings.mail_code_only_notifications);
                            ui.separator();
                            setting_row(ui,crate::tr!("验证码高亮", "Highlight Verification Codes"),crate::tr!("识别到验证码时在岛上放大显示，点击即复制", "Show a large code on the island. Click to copy."),&mut self.settings.mail_code);
                            ui.separator();
                            ui.add_enabled_ui(self.settings.mail_code,|ui|{
                                setting_row(ui,crate::tr!("避让时弹出验证码", "Show Codes While Hidden"),crate::tr!("自动避让时短暂显示新收到的验证码，点击即可复制", "Briefly show new codes even when the island hides automatically. Click to copy."),&mut self.settings.mail_code_popup);
                            });
                            ui.separator();
                            let sync_before=self.settings.mail_sync_operations;
                            ui.add_enabled_ui(self.mail.manage.pending.is_empty(),|ui|{
                                setting_row(ui,crate::tr!("同步邮件操作到邮箱", "Sync Mail Changes"),crate::tr!("已读、删除和恢复同步到邮箱；关闭时只整理岛仔里的记录，切换不会补交之前的操作", "Sync read, delete, and restore actions to your mail server. Changes made while this setting is off stay in Daozai."),&mut self.settings.mail_sync_operations);
                            });
                            if sync_before!=self.settings.mail_sync_operations{self.mail_manage_mode_changed();}
                            ui.separator();
                            ui.horizontal(|ui|{
                                ui.vertical(|ui|{
                                    ui.spacing_mut().item_spacing.y=2.0;
                                    ui.label(egui::RichText::new(crate::tr!("会议提前", "Meeting Alert Lead Time")).size(13.0).color(settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41))));
                                    ui.label(egui::RichText::new(crate::tr!("{} 分钟 · 与日程共用", "{} min · Shared with Calendar";self.settings.mail_ics)).size(11.5).color(settings_color(ctx,Color32::from_gray(175),Color32::from_gray(90))));
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{if ui.button(crate::tr!("在日程中设置 ›", "Open Calendar Settings ›")).clicked(){self.settings_tab=8;}});
                            });
                            settings_advanced(ui,"settings-mail-advanced",|ui|{
                                setting_choices(ui,crate::tr!("验证码隐藏", "Hide Codes"),&mut self.settings.mail_code_hide_seconds,[30,60,300],crate::tr!("秒", "s"));
                                settings_hint(ui,crate::tr!("明确有效时长更短时提前隐藏；隐藏不代表失效，主动查看后 15 秒再次隐藏。", "Codes with a shorter expiration hide sooner. Revealed codes hide again after 15 seconds."));
                                setting_choices(ui,crate::tr!("检查间隔", "Check Interval"),&mut self.settings.mail_interval,[60,120,300],crate::tr!("秒", "s"));
                                settings_hint(ui,crate::tr!("支持推送的邮箱实时收信；间隔只用于不支持推送的邮箱。", "Accounts with push get mail in real time. This interval applies to the other accounts."));
                            });
                        });
                        ui.horizontal(|ui|{
                            settings_label(ui,crate::tr!("邮箱账号", "Mail Accounts"));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::BOTTOM),|ui|{if ui.button(crate::tr!("＋ 添加邮箱", "＋ Add Account")).clicked(){add_mail=true;}});
                        });
                        settings_card(ui,|ui|{
                            if self.mail.accounts.is_empty(){ui.label(egui::RichText::new(crate::tr!("还没有邮箱。点「＋ 添加邮箱」，保存后自动连接。", "Add a mail account to connect.")).size(12.0).color(settings_color(ctx,Color32::from_gray(195),Color32::from_gray(60))));}
                            let total=self.mail.accounts.len();
                            let(mut changed,mut remove,mut test)=(false,None,None);
                            for i in 0..total{
                                let(email,provider)=(self.mail.accounts[i].email.clone(),self.mail.accounts[i].provider);
                                let status=self.mail.status_of(&email).label();
                                let mut on=self.mail.accounts[i].enabled;
                                if i>0{ui.separator();}
                                ui.label(egui::RichText::new(&email).size(13.0).color(settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41))));
                                ui.label(egui::RichText::new(format!("{} · {}",provider.label(),status)).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                                if provider == crate::mail::Provider::Gmail
                                    && mail_connection_choice(ui, ("mail-account-connection", email.as_str()), &mut self.mail.accounts[i].use_windows_proxy)
                                {
                                    changed = true;
                                    self.mail.note = crate::tr!("{email}：连接方式已更新", "{email}: Connection updated";);
                                }
                                ui.horizontal(|ui|{
                                    if ui.add_sized([66.0,30.0],egui::Button::new(crate::tr!("测试", "Test"))).clicked(){test=Some(i);}
                                    if ui.add_sized([66.0,30.0],egui::Button::new(crate::tr!("删除", "Remove"))).clicked(){remove=Some(i);}
                                    ui.add_space(8.0);
                                    ui.label(egui::RichText::new(crate::tr!("启用", "Enabled")).size(12.0).color(settings_color(ctx,Color32::from_gray(190),Color32::from_gray(65))));
                                    if switch(ui,&mut on){self.mail.accounts[i].enabled=on;changed=true;}
                                });
                            }
                            if changed{self.mail_accounts_changed();}
                            if let Some(i)=remove{
                                let email=self.mail.accounts[i].email.clone();
                                let credential=self.mail.accounts[i].credential_key();
                                self.mail.accounts.remove(i);
                                crate::mail::secrets::delete(&credential);
                                self.mail.status.remove(&email.to_ascii_lowercase());
                                self.mail.note=crate::tr!("{email}：已移除，凭据已从系统凭据管理器删除", "{email}: Account and stored credentials removed";);
                                self.mail_accounts_changed();
                            }
                            if let Some(i)=test{
                                let account=self.mail.accounts[i].clone();
                                if let Err(error)=account.endpoint(){
                                    self.mail.note=error;
                                }else{
                                match crate::mail::secrets::load(&account.credential_key()){
                                    Ok(pass)=>{self.mail.testing=Some(account.email.clone());self.mail.note=crate::tr!("{}：正在测试连接…", "{}: Testing connection…";account.email);self.pending.push(Cmd::MailTest(account,pass));}
                                    Err(e)=>self.mail.note=format!("{}：{e}",account.email),
                                }
                                }
                            }
                                                    if !self.mail.note.is_empty(){ui.add_space(3.0);ui.add(egui::Label::new(egui::RichText::new(&self.mail.note).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75)))).wrap());}
                        });
                        });
                        #[cfg(feature="sdk-js")]
                        self.plugins.settings(ui,"mail",on);
                        // 添加邮箱：一次性的长表单放进弹窗，页面上只保留账号列表。
                        let form_id=egui::Id::new("settings-mail-add");
                        if add_mail {self.mail.form.open=true;}
                        if self.mail.form.open {
                            let mut close=false;
                            let modal=egui::Modal::new(form_id).frame(settings_modal_frame(ctx)).backdrop_color(Color32::from_black_alpha(110)).show(ctx,|ui|{
                            ui.set_width(440.0);
                            settings_apply_style(ui);if settings_modal_title(ui,crate::tr!("添加邮箱", "Add Mail Account")){close=true;}
                            ui.spacing_mut().item_spacing.y=8.0;
                            settings_control_row(ui,crate::tr!("邮箱服务", "Provider"),56.0,|ui|{
                                let width=if crate::locale::is_english(){188.0}else{160.0};
                                egui::ComboBox::from_id_salt("mail-provider").width(width).selected_text(self.mail.form.provider.label()).show_ui(ui,|ui|{
                                    for p in crate::mail::Provider::ALL{if ui.selectable_label(self.mail.form.provider==p,p.label()).clicked(){self.mail.form.provider=p;}}
                                }).response
                            });
                            ui.add_space(5.0);
                            let microsoft=self.mail.form.provider==crate::mail::Provider::Microsoft;
                            ui.label(egui::RichText::new(if microsoft{crate::tr!("连接微软邮箱", "Connect a Microsoft Account")}else{crate::tr!("获取授权码或专用密码", "Get an app password or authorization code")}).size(12.5).strong());
                            ui.add(egui::Label::new(egui::RichText::new(self.mail.form.provider.hint()).size(12.0).color(settings_color(ctx,Color32::from_gray(200),Color32::from_gray(55)))).wrap());
                            let (label,url)=self.mail.form.provider.setup_link();
                            if !url.is_empty() && ui.link(label).clicked(){self.pending.push(Cmd::OpenUrl(url.into()));}
                            ui.add_space(8.0);
                            if self.mail.form.provider==crate::mail::Provider::Custom {
                                settings_control_row(ui,crate::tr!("IMAP 主机", "IMAP Host"),80.0,|ui|{ui.text_edit_singleline(&mut self.mail.form.custom.host)});
                                settings_control_row(ui,crate::tr!("TLS 端口", "TLS Port"),80.0,|ui|{ui.add(egui::DragValue::new(&mut self.mail.form.custom.port).range(1..=65535))});
                                settings_control_row(ui,crate::tr!("登录用户名", "Username"),80.0,|ui|{ui.add(egui::TextEdit::singleline(&mut self.mail.form.custom.username).vertical_align(egui::Align::Center).hint_text(crate::tr!("留空使用邮箱地址", "Leave blank to use your email address")))});
                            }
                            if !microsoft{
                            let input_width=(ui.available_width()-56.0-48.0-2.0*ui.spacing().item_spacing.x).max(100.0);
                            settings_control_row(ui,crate::tr!("邮箱", "Email"),56.0,|ui|{
                                ui.add_sized([input_width,30.0],egui::TextEdit::singleline(&mut self.mail.form.email).vertical_align(egui::Align::Center).hint_text(crate::tr!("输入邮箱地址", "Enter email address")))
                            });
                            let gmail = self.mail.form.provider == crate::mail::Provider::Gmail;
                            if gmail {
                                mail_connection_choice(ui, "mail-form-connection", &mut self.mail.form.use_windows_proxy);
                            }
                            let target = crate::mail::Account {
                                custom: (self.mail.form.provider == crate::mail::Provider::Custom).then(|| self.mail.form.custom.clone()),
                                email: self.mail.form.email.trim().to_owned(),
                                provider: self.mail.form.provider,
                                enabled: true,
                                use_windows_proxy: gmail && self.mail.form.use_windows_proxy,
                            };
                            let unsupported=target.requires_microsoft_oauth();
                            if unsupported{ui.add(egui::Label::new(crate::mail::Provider::Microsoft.hint()).wrap());}
                            ui.add_enabled_ui(!unsupported,|ui|{
                            settings_control_row(ui,crate::tr!("授权码", "App Password"),56.0,|ui|{
                                let field=ui.add_sized([input_width,30.0],egui::TextEdit::singleline(&mut self.mail.form.password).vertical_align(egui::Align::Center).password(!self.mail.form.show).hint_text(crate::tr!("输入邮箱授权码", "Enter mail app password")));
                                if ui.add_sized([48.0,30.0],egui::Button::new(if self.mail.form.show{crate::tr!("隐藏", "Hide")}else{crate::tr!("显示", "Show")})).clicked(){self.mail.form.show=!self.mail.form.show;}
                                field
                            });
                            ui.horizontal(|ui|{
                                let test = ui.button(crate::tr!("测试连接", "Test Connection")).clicked();
                                let save = ui.button(crate::tr!("保存并开始监控", "Save and Connect")).clicked();
                                if test || save {
                                    let email = target.email.clone();
                                    if !email.contains('@'){self.mail.note=crate::tr!("请先填邮箱地址", "Enter an email address.").into();}
                                    else if let Err(error)=target.endpoint(){self.mail.note=error;}
                                    else if self.mail.form.password.is_empty(){self.mail.note=crate::tr!("请先填授权码（不是邮箱登录密码）", "Enter an app password or authorization code.").into();}
                                    else if test {
                                        self.mail.testing=Some(email.clone());
                                        self.mail.note=crate::tr!("{email}：正在测试连接…", "{email}: Testing connection…";);
                                        self.pending.push(Cmd::MailTest(target, self.mail.form.password.clone()));
                                    } else {
                                        match crate::mail::secrets::save(&target.credential_key(),&self.mail.form.password){
                                            Ok(())=>{
                                                if let Some(slot)=self.mail.accounts.iter_mut().find(|a|a.email.eq_ignore_ascii_case(&email)){*slot=target;}else{self.mail.accounts.push(target);}
                                                self.mail.form.password.clear();
                                                self.mail.note=crate::tr!("{email}：已保存，正在连接…", "{email}: Saved. Connecting…";);
                                                self.mail_accounts_changed();
                                            }
                                            Err(e)=>self.mail.note=e,
                                        }
                                    }
                                }
                            });
                            ui.label(egui::RichText::new(crate::tr!("授权码存储在 Windows 凭据管理器中。", "App passwords are stored in Windows Credential Manager.")).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            });
                            }
                                                    if !self.mail.note.is_empty(){ui.add_space(3.0);ui.add(egui::Label::new(egui::RichText::new(&self.mail.note).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75)))).wrap());}
                            });
                            // 保存后弹窗保持打开，结果和「测试连接」都在这里；用户自己关闭。
                            if close || modal.should_close() {
                                self.mail.form.open = false;
                                self.mail.form.use_windows_proxy = false;
                            }
                        }
                    }
                    8=>{
                        ui.spacing_mut().item_spacing.y=4.0;
                        let mut open_add=false;
                        let on=self.settings_feature_header(ui,crate::app::CALENDAR_PAGE,crate::tr!("月历、邮件邀请与工作日程", "Calendar, email invitations, and work events"),|_,_|{});
                        ui.add_enabled_ui(on,|ui|{
                        settings_label(ui,crate::tr!("设置", "Settings"));
                        settings_card(ui,|ui|{
                            setting_row(ui,crate::tr!("自动同步", "Auto Sync"),crate::tr!("每 5 分钟更新日程；关闭后可点「立即同步」", "Refresh events every 5 minutes. You can also sync manually."),&mut self.settings.calendar_auto_sync);
                            ui.separator();
                            setting_choices(ui,crate::tr!("会议提前", "Alert Lead"),&mut self.settings.mail_ics,[5,15,30],crate::tr!("分钟", " min"));
                            settings_hint(ui,crate::tr!("与邮件中的会议邀请共用提醒，同一场会议只提醒一次。", "Calendar and email invitations share one alert per meeting."));
                        });
                        #[cfg(feature="sdk-js")] self.plugins.settings(ui,"calendar",on);
                        settings_label(ui,crate::tr!("日历账号", "Calendar Account"));
                        let mut import=false;
                        settings_card(ui,|ui|{
                        if let Some(cfg)=self.calendar.config.clone(){
                                let n=self.calendar.events.len();
                                // 一行：平台图标、名称与状态，右侧立即同步和断开。
                                ui.horizontal(|ui|{
                                    let (rect,_)=ui.allocate_exact_size(egui::vec2(28.0,28.0),egui::Sense::hover());
                                    ui.painter().rect_filled(rect,7.0,Color32::from_rgb(51,112,255));
                                    ui.painter().text(rect.center(),egui::Align2::CENTER_CENTER,cfg.provider.label().chars().next().unwrap_or('日'),egui::FontId::proportional(13.0),Color32::WHITE);
                                    ui.vertical(|ui|{
                                        ui.spacing_mut().item_spacing.y=2.0;
                                        ui.label(egui::RichText::new(crate::tr!("{} · 最后同步 {}", "{} · Last synced {}";cfg.provider.label(),if self.calendar.last_sync.is_empty(){"—".to_string()}else{self.calendar.last_sync.clone()})).size(13.0).color(settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41))));
                                        let status = if self.calendar.connected {
                                            if n == 0 && !self.calendar.warning.is_empty() { crate::tr!("● 已连接 · 日程同步不完整", "● Connected · Incomplete sync").into() }
                                            else { crate::tr!("● 已连接 · 未来 24 小时 {n} 个日程", "● Connected · {n} events in the next 24 hours";) }
                                        } else if self.calendar.failures == 0 { crate::tr!("● 正在连接…", "● Connecting…").into() }
                                        else { crate::tr!("● 上次连接失败 · 已知 {n} 个日程", "● Last connection failed · {n} known events";) };
                                        ui.label(egui::RichText::new(status).size(11.5).color(if self.calendar.connected{settings_color(ctx,Color32::from_rgb(120,220,160),Color32::from_rgb(24,121,64))}else{settings_color(ctx,Color32::from_rgb(240,180,110),Color32::from_rgb(145,89,12))}));
                                    });
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                                        if ui.add_enabled(!self.calendar.testing,egui::Button::new(crate::tr!("断开", "Disconnect"))).clicked(){self.pending.push(Cmd::CalendarForget);}
                                        if ui.button(crate::tr!("立即同步", "Sync Now")).clicked(){self.calendar.note=crate::tr!("正在同步…", "Syncing…").into();self.calendar.note_error=false;self.pending.push(Cmd::CalendarSync);}
                                    });
                                });
                                if let Some(feed)=self.calendar.feeds.iter().find(|feed|feed.config==cfg) {
                                    let status=if feed.month.loading {crate::tr!("正在同步本月日程…", "Syncing this month's events…").to_owned()}
                                        else if !feed.month.error.is_empty(){crate::tr!("本月同步失败：{}", "Monthly sync failed: {}";feed.month.error)}
                                        else if feed.month.loaded==Some(self.calendar.view.month){crate::tr!("{} {} {} 个日程", "{} · {} · Events: {}";self.calendar.view.month.format("%Y-%m"),if feed.month.warning.is_empty(){crate::tr!("已同步", "Synced")}else{crate::tr!("已读取", "Loaded")},feed.month.events.len())}
                                        else {String::new()};
                                    if !status.is_empty(){ui.add(egui::Label::new(egui::RichText::new(status).size(12.0)).wrap());}
                                    if !feed.month.warning.is_empty(){ui.add(egui::Label::new(egui::RichText::new(crate::tr!("本月部分日程未同步：{}", "Some events this month did not sync: {}";feed.month.warning)).size(12.0).color(settings_color(ctx,Color32::from_rgb(238,181,91),Color32::from_rgb(139,88,12)))).wrap());}
                                }
                                if !self.calendar.warning.is_empty(){ui.add(egui::Label::new(egui::RichText::new(crate::tr!("同步提示：{}", "Sync notice: {}";self.calendar.warning)).size(12.0).color(settings_color(ctx,Color32::from_rgb(238,181,91),Color32::from_rgb(139,88,12)))).wrap());}
                                if !self.calendar.error.is_empty(){
                                    ui.add(egui::Label::new(egui::RichText::new(&self.calendar.error).size(12.0).color(settings_color(ctx,Color32::from_rgb(240,96,96),Color32::from_rgb(184,34,34)))).wrap());
                                }
                                ui.separator();
                        }else{
                            ui.label(egui::RichText::new(crate::tr!("还没有连接日历。添加飞书、钉钉等日历，或导入 .ics 文件。", "Connect a calendar such as Feishu or DingTalk, or import an .ics file.")).size(12.0).color(settings_color(ctx,Color32::from_gray(195),Color32::from_gray(60))));
                        }
                        ui.horizontal(|ui|{
                            if ui.button(if self.calendar.config.is_some(){crate::tr!("更换日历", "Change Calendar")}else{crate::tr!("＋ 添加日历", "＋ Add Calendar")}).clicked(){open_add=true;}
                            if ui.button(crate::tr!("导入 .ics 文件", "Import .ics")).clicked(){import=true;}
                        });
                        if !self.calendar.import_note.is_empty(){settings_hint(ui,&self.calendar.import_note);}
                        });
                        if import {self.pending.push(Cmd::CalendarImport);}
                        });
                        // 添加日历：选平台、填账号、获取方法、导入 .ics 都在弹窗里。
                        let add_id=egui::Id::new("settings-calendar-add");
                        if open_add {self.calendar.form.show_add_dialog();}
                        if self.calendar.form.open {
                            let mut close=false;
                            let modal=egui::Modal::new(add_id.with("modal")).frame(settings_modal_frame(ctx)).backdrop_color(Color32::from_black_alpha(110)).show(ctx,|ui|{
                            ui.set_width(460.0);
                            ui.spacing_mut().item_spacing.y=6.0;
                            settings_apply_style(ui);if settings_modal_title(ui,crate::tr!("添加日历", "Add Calendar")){close=true;}
                            settings_label(ui,crate::tr!("选择日历平台", "Calendar Provider"));
                            egui::Frame::new().fill(settings_color(ctx,Color32::from_rgb(29,29,31),Color32::from_rgb(236,239,244))).corner_radius(8.0).inner_margin(3).show(ui,|ui|{
                                ui.set_min_width(ui.available_width());
                                ui.spacing_mut().item_spacing.x=2.0;
                                // 六个平台分两行：飞书 / 钉钉 / 企业微信，iCloud / CalDAV / Exchange。
                                let width=((ui.available_width()-4.0)/3.0).max(80.0);
                                for row in crate::calendar::Provider::ALL.chunks(3){
                                    ui.horizontal(|ui|{
                                        for &p in row{
                                            let selected=self.calendar.form.provider==p;
                                            let button=egui::Button::new(egui::RichText::new(p.label()).size(13.0).color(if selected{settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41))}else{settings_color(ctx,Color32::from_gray(190),Color32::from_gray(65))}))
                                                .fill(if selected{settings_color(ctx,Color32::from_rgb(81,81,85),Color32::from_rgb(208,217,231))}else{Color32::TRANSPARENT})
                                                .stroke(egui::Stroke::NONE).corner_radius(6.0);
                                            let button=ui.add_enabled_ui(!self.calendar.testing,|ui|ui.add_sized([width,30.0],button)).inner;
                                            let button=match p{
                                                crate::calendar::Provider::ICloud=>button.on_hover_text(crate::tr!("苹果日历：Apple ID + App 专用密码", "Apple Calendar: Use your Apple ID and an app-specific password")),
                                                crate::calendar::Provider::Custom=>button.on_hover_text(crate::tr!("任意 CalDAV 日历：Nextcloud、群晖、Fastmail 等", "Any CalDAV calendar, including Nextcloud, Synology, and Fastmail")),
                                                crate::calendar::Provider::Exchange=>button.on_hover_text(crate::tr!("公司自建或第三方 Exchange 日历（ActiveSync），只读同步", "Read-only sync for company or third-party Exchange calendars (ActiveSync)")),
                                                _=>button,
                                            };
                                            if button.clicked() && !selected{
                                                self.select_calendar_provider(p);
                                            }
                                        }
                                    });
                                }
                            });
                            ui.add_space(7.0);
                            ui.horizontal_top(|ui|{
                                ui.allocate_ui_with_layout(egui::vec2(50.0,18.0),egui::Layout::left_to_right(egui::Align::Center),|ui|{ui.set_min_size(egui::vec2(50.0,18.0));ui.label(egui::RichText::new(crate::tr!("服务器", "Server")).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));});
                                if self.calendar.form.provider.custom_server(){
                                    ui.add_sized([ui.available_width(),22.0],egui::TextEdit::singleline(&mut self.calendar.form.server).vertical_align(egui::Align::Center)
                                        .hint_text(egui::RichText::new(self.calendar.form.provider.server_hint()).color(settings_color(ctx,Color32::from_gray(155),Color32::from_gray(100)))));
                                }else{
                                    ui.add(egui::Label::new(egui::RichText::new(self.calendar.form.provider.server()).size(12.0).color(settings_color(ctx,Color32::from_gray(205),Color32::from_gray(55)))).wrap());
                                }
                            });
                            settings_label(ui,crate::tr!("连接账号", "Connect Account"));
                            ui.scope(|ui|{
                                ui.visuals_mut().extreme_bg_color=settings_color(ctx,Color32::from_rgb(25,25,28),Color32::from_rgb(244,246,249));
                            let input_width=(ui.available_width()-50.0-48.0-2.0*ui.spacing().item_spacing.x).max(80.0);
                                ui.horizontal(|ui|{
                                    ui.allocate_ui_with_layout(egui::vec2(50.0,30.0),egui::Layout::left_to_right(egui::Align::Center),|ui|{ui.set_min_size(egui::vec2(50.0,30.0));ui.label(egui::RichText::new(crate::tr!("用户名", "Username")).size(13.0).color(settings_color(ctx,Color32::from_gray(210),Color32::from_gray(55))));});
                                    let user=ui.add_sized([input_width,30.0],egui::TextEdit::singleline(&mut self.calendar.form.username).vertical_align(egui::Align::Center)
                                        .hint_text(egui::RichText::new(crate::tr!("输入用户名或粘贴账号信息", "Enter a username or paste account details")).color(settings_color(ctx,Color32::from_gray(155),Color32::from_gray(100)))));
                                    if user.changed(){
                                        let pasted=self.calendar.form.username.clone();
                                        if let Some((u,p))=crate::calendar::parse_paste(&pasted){
                                            self.calendar.form.username=u;
                                            self.calendar.form.password=p;
                                            self.calendar.note=crate::tr!("已从粘贴内容中填入用户名和密码", "Filled in the username and password from the pasted text").into();
                                            self.calendar.note_error=false;
                                        }
                                    }
                                });
                                ui.add_space(5.0);
                                ui.horizontal(|ui|{
                                    ui.allocate_ui_with_layout(egui::vec2(50.0,30.0),egui::Layout::left_to_right(egui::Align::Center),|ui|{ui.set_min_size(egui::vec2(50.0,30.0));ui.label(egui::RichText::new(crate::tr!("密码", "Password")).size(13.0).color(settings_color(ctx,Color32::from_gray(210),Color32::from_gray(55))));});
                                    ui.add_sized([input_width,30.0],egui::TextEdit::singleline(&mut self.calendar.form.password).vertical_align(egui::Align::Center)
                                        .password(!self.calendar.form.show).hint_text(egui::RichText::new(crate::tr!("输入平台生成的密码", "Enter the password generated by your provider")).color(settings_color(ctx,Color32::from_gray(155),Color32::from_gray(100)))));
                                    if ui.add_sized([48.0,30.0],egui::Button::new(if self.calendar.form.show{crate::tr!("隐藏", "Hide")}else{crate::tr!("显示", "Show")})).clicked(){self.calendar.form.show=!self.calendar.form.show;}
                                });
                            });
                            ui.add_space(7.0);
                            let guide=if self.calendar.form.guide_open{crate::tr!("如何获取用户名和密码？（点击收起）", "How do I get my username and password? ▴")}else{crate::tr!("如何获取用户名和密码？", "How do I get my username and password?")};
                            if ui.link(egui::RichText::new(guide).color(settings_color(ctx,Color32::from_rgb(120,185,245),Color32::from_rgb(26,100,177)))).clicked(){self.calendar.form.guide_open=!self.calendar.form.guide_open;}
                            if self.calendar.form.guide_open{
                                ui.add_space(4.0);
                                for(i,step)in self.calendar.form.provider.guide().iter().enumerate(){
                                    ui.label(egui::RichText::new(format!("{}. {}",i+1,step)).size(12.0).color(settings_color(ctx,Color32::from_gray(200),Color32::from_gray(55))));
                                }
                            }
                            ui.add_space(9.0);
                            let busy=self.calendar.testing;
                            let label=if busy{crate::tr!("正在测试连接…", "Testing connection…")}else{crate::tr!("测试并保存", "Test and Save")};
                            let btn=egui::Button::new(egui::RichText::new(label).size(13.0).strong().color(Color32::WHITE))
                                .fill(if busy{settings_color(ctx,Color32::from_rgb(70,70,76),Color32::from_rgb(213,219,227))}else{Color32::from_rgb(45,105,165)})
                                .corner_radius(7.0);
                            if ui.add_enabled_ui(!busy,|ui|ui.add_sized([130.0,32.0],btn)).inner.clicked(){
                                let user=self.calendar.form.username.trim().to_string();
                                let custom=self.calendar.form.provider.custom_server();
                                let server=crate::calendar::normalize_server(&self.calendar.form.server);
                                if custom && server.is_none(){self.calendar.note=crate::tr!("请填写以 https:// 开头的 CalDAV 服务器地址", "Enter a CalDAV server URL starting with https://.").into();self.calendar.note_error=true;}
                                else if user.is_empty(){self.calendar.note=crate::tr!("请先填用户名", "Enter a username.").into();self.calendar.note_error=true;}
                                else if self.calendar.form.password.is_empty(){self.calendar.note=crate::tr!("请先填密码", "Enter a password.").into();self.calendar.note_error=true;}
                                else{
                                    let cfg=crate::calendar::Config{provider:self.calendar.form.provider,username:user,href:None,server:if custom{server}else{None}};
                                    self.calendar.testing=true;
                                    self.calendar.form.close_after_save=true;
                                    self.calendar.test_password=self.calendar.form.password.clone();
                                    self.calendar.note=crate::tr!("正在连接日历…", "Connecting to calendar…").into();
                                    self.calendar.note_error=false;
                                    self.pending.push(Cmd::CalendarTest(cfg,self.calendar.form.password.clone()));
                                }
                            }
                            ui.add_space(5.0);
                            ui.label(egui::RichText::new(crate::tr!("连接成功后保存，密码存储在 Windows 凭据管理器中。", "After a successful connection, the password is saved in Windows Credential Manager.")).size(11.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            if !self.calendar.note.is_empty(){
                                ui.add_space(5.0);
                                let color=if self.calendar.note_error{settings_color(ctx,Color32::from_rgb(255,125,125),Color32::from_rgb(184,34,34))}else{settings_color(ctx,Color32::from_gray(210),Color32::from_gray(55))};
                                ui.add(egui::Label::new(egui::RichText::new(&self.calendar.note).size(12.0).color(color)).wrap());
                            }
                            });
                            if close || modal.should_close() {self.calendar.form.dismiss_add_dialog();}
                        }
                    }
                    _=>{
                        settings_label(ui,crate::tr!("岛仔 Daozai", "Daozai"));
                        settings_card(ui,|ui|{
                            ui.horizontal(|ui|{
                                ui.label(egui::RichText::new(crate::tr!("版本 {}", "Version {}";env!("CARGO_PKG_VERSION"))).size(13.0));
                                ui.add_space(8.0);
                                ui.vertical(|ui|self.updates.ui(ui));
                            });
                            ui.label(egui::RichText::new(crate::tr!("桌面顶部的音乐、专注、提醒与日程小助手。", "Music, focus timers, alerts, and your calendar at the top of your desktop.")).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            ui.horizontal_wrapped(|ui|{
                                if ui.button(crate::tr!("打开本地数据目录", "Open Data Folder")).clicked(){self.pending.push(Cmd::Open(crate::model::config_dir()));}
                                if ui.button(crate::tr!("收集诊断", "Collect Diagnostics")).clicked(){
                                    // 另起 `daozai.exe --collect-diagnostics`：在新窗口里收集，诊断包保存到桌面并自动选中。
                                    if crate::diagnostics_tool::launch().is_err(){self.say(crate::tr!("无法启动诊断收集，请从开始菜单打开「收集岛仔诊断」", "Could not open diagnostics. Launch Daozai Diagnostics from the Start menu."));}
                                }
                                ui.label(egui::RichText::new(crate::tr!("设备图标：Solar Icons · 480 Design", "Device icons: Solar Icons · 480 Design")).size(11.0).color(settings_color(ctx,Color32::from_gray(150),Color32::from_gray(105))));
                                ui.hyperlink_to("CC BY 4.0", "https://creativecommons.org/licenses/by/4.0/");
                            });
                        });
                    }
                    }
                });
                #[cfg(all(windows,feature="sdk-js"))]
                if tab==SETTINGS_TAB_PLUGINS && plugin.is_none() && self.plugins.market_visible(ui) {
                    self.plugins.market_return_top(ui,&_scroll_output);
                }
            });
            self.avoidance.dialog(ctx,&mut self.settings);
            if before!=format!("{:?}",self.settings){self.settings.save();ctx.request_repaint_of(egui::ViewportId::ROOT);}
            ctx.set_style(original_style);
        });
        if !self.settings_open { self.window_layout().close(); }
        if self.settings_open&&self.module_on(crate::app::WEATHER_PAGE) {self.weather_tutorial_ui(ctx);}
        else {self.weather_source.close();}
    }
}
