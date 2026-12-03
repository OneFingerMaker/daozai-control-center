//! Notification actions share the existing delivery permissions and account routes.
use crate::{app::{App, Cmd, MAIL_PAGE}, extras::{Alert, AlertSource}, system_controls::View};

pub(crate) fn copy_allowed(settings:&crate::model::Settings,apps:&crate::model::NotificationApps,alert:&Alert)->bool {
    let AlertSource::External(id)=&alert.source else {return false;};
    settings.notifications && settings.read_notifications && settings.notification_preview
        && !apps.hide_preview(id)
        && crate::messenger::NotificationFilter::for_settings(settings).allows(id)
        && !crate::messenger::suppresses_toast(&alert.title,id,crate::messenger::toast_suppression(settings))
        && apps.items.iter().any(|(key,_,on)|key==id && *on)
}

impl App {
    pub fn notification_dnd(&self) -> bool { self.notification_center.dnd }

    pub(crate) fn set_notification_dnd(&mut self, on: bool) {
        let result=self.notification_center.set_dnd(on);
        if on { self.silence_notification_delivery(); }
        self.notification_center.message=match result {
            Ok(())=>if on {crate::tr!("岛内勿扰已开启，通知仍收进中心", "Quiet is on. Notifications still arrive here.")}else{crate::tr!("岛内勿扰已关闭，不补弹之前的通知", "Quiet is off. Earlier notifications won't pop up.")}.into(),
            Err(_)=>crate::tr!("当前设置已生效，但未能保存，请检查数据目录", "Applied for this session, but couldn't save. Check the data folder.").into(),
        };
    }

    pub(crate) fn silence_notification_delivery(&mut self) {
        self.alerts.clear(); self.notice=None; self.hud_notice=None;
        self.notification_bell_until=0.0; self.mail.bell_at=None;
        self.pending.retain(|cmd|!matches!(cmd,Cmd::Notify(..)));
    }

    pub(crate) fn open_notification_center(&mut self) -> bool {
        if self.control_center_open {self.controls.show(View::Notifications);}
        else if !self.open_control_view(View::Notifications) {return false;}
        self.notification_center.selected=None;
        true
    }

    pub(crate) fn notification_copy_allowed(&self, alert: &Alert) -> bool {
        copy_allowed(&self.settings,&self.notification_apps,alert)
    }

    pub(crate) fn notification_code_status(&self, id: u64) -> Option<&'static str> {
        let entry=self.notification_center.find(id)?;
        if !entry.had_code {return None;}
        if !matches!(entry.alert.source,AlertSource::External(_)) {
            return Some(if crate::notification_center::source_key(&entry.alert)==crate::notification_center::SourceKey::Mail {
                crate::tr!("请到邮箱复制", "Copy in Mail")
            }else{crate::tr!("请查看原来源", "Check original source")});
        }
        Some(if !self.notification_copy_allowed(&entry.alert) {
            crate::tr!("隐私设置已隐藏验证码", "Code hidden by privacy settings")
        } else if self.notification_center.can_copy(id,self.t) {
            crate::tr!("可复制验证码", "Code ready to copy")
        } else {crate::tr!("复制时限已过，原通知仍可查看", "Copy window ended. The notification is still available.")})
    }

    pub(crate) fn copy_notification_code(&mut self, id: u64, cmds: &mut Vec<Cmd>) {
        if self.notification_code_ready(id) { cmds.push(Cmd::CopyNotificationCode(id)); }
        else {self.notification_center.message=crate::tr!("当前无法复制，请查看通知来源或隐私设置", "Code unavailable. Check the source or privacy settings.").into();}
    }

    pub(crate) fn notification_code_ready(&self,id:u64)->bool {
        self.notification_center.find(id).is_some_and(|e|self.notification_copy_allowed(&e.alert))
            && self.notification_center.can_copy(id,self.t)
    }

    /// Called immediately before the native sensitive clipboard transaction.
    /// The side-effect command never carries the secret in debug output.
    pub fn notification_code_for_copy(&mut self, id: u64, now: f64) -> Option<String> {
        self.notification_center.expire(now);
        if !self.notification_center.find(id).is_some_and(|e|self.notification_copy_allowed(&e.alert)) {return None;}
        self.notification_center.code_for_copy(id,now).map(str::to_owned)
    }

    pub fn notification_code_copy_finished(&mut self, id: u64, result: Result<(),String>) {
        let text=if result.is_ok() {crate::tr!("验证码已复制", "Code copied")}
            else {crate::tr!("未能复制验证码，请检查复制时限或剪贴板后重试", "Couldn't copy. Check the copy window or clipboard and try again.")};
        if result.is_ok() {self.notification_center.mark_read(id);}
        self.notification_center.message=text.into();
        self.say(text);
    }

    pub(crate) fn notification_item_actionable(&self, id: u64) -> bool {
        let Some(entry)=self.notification_center.find(id) else {return false;};
        if entry.alert.messenger().is_some() {return true;}
        match &entry.alert.source {
            AlertSource::External(_)=>false,
            #[cfg(windows)]
            AlertSource::Plugin{source,id}=>self.plugin_notice_ui.find(source,id).is_some(),
            AlertSource::MailCode(..)=>self.module_on(MAIL_PAGE),
            AlertSource::Internal=>entry.alert.meeting.is_some() || self.module_on(if entry.alert.title=="蓝牙设备" {crate::app::BLUETOOTH_PAGE}else{entry.alert.page}),
            AlertSource::Messenger(_)=>true,
        }
    }

    pub(crate) fn open_notification_item(&mut self, id: u64, cmds: &mut Vec<Cmd>) {
        if !self.notification_item_actionable(id) {return;}
        let Some(entry)=self.notification_center.find(id) else {return;};
        let alert=entry.alert.clone();
        self.notification_center.mark_read(id);
        if let Some(client)=alert.messenger() {
            cmds.push(Cmd::ViewMessenger(alert.unread.unwrap_or_else(||self.latest_unread(client))));
            return;
        }
        match &alert.source {
            #[cfg(windows)]
            AlertSource::Plugin{source,id}=>self.open_plugin_notice(source,id,cmds),
            AlertSource::MailCode(..)=>self.show_page(MAIL_PAGE),
            AlertSource::Internal=>if let Some((meeting,_))=alert.meeting {self.open_calendar(Some(meeting));}
                else {self.show_page(if alert.title=="蓝牙设备" {crate::app::BLUETOOTH_PAGE}else{alert.page});},
            _=>{},
        }
    }
}
