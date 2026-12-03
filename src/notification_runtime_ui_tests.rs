use super::{ENV_LOCK,H};
use crate::{app::{Cmd, Messenger, Unread, NotificationSound, TODO_PAGE}, extras::AlertSource, notification_center::{source_key,SourceKey}};
use eframe::egui::Id;

fn connected() -> H {
    let mut h=H::new();
    h.app.settings.read_notifications=true;
    h.app.settings.notification_preview=true;
    h.app.settings.pet=false;
    h
}
fn receive(h:&mut H,body:&str)->u64 {
    h.app.receive_notification("Example app".into(),"example.notification".into(),body.into());
    h.app.notification_center.entries.front().unwrap().id
}

#[test]
fn system_notice_code_receipt_preserves_full_masked_record_and_only_copies_by_id() {
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=connected();
    let body=format!("验证码 482761，有效期为30秒。\n{}\nFinal notification line", "A long readable notification. ".repeat(30));
    let id=receive(&mut h,&body);
    assert!(h.app.history.is_empty(),"legacy self-echo history keeps its internal-only contract");
    let entry=h.app.notification_center.find(id).unwrap();
    assert_eq!(source_key(&entry.alert),SourceKey::App("example.notification".into()));
    assert!(entry.alert.body.ends_with("Final notification line"));
    assert!(!format!("{:?}",entry.alert).contains("482761"));
    assert_eq!(h.app.alerts[0].notice_id,id);
    assert!(h.app.alerts[0].body.chars().count()<=300);
    let mut cmds=vec![];h.app.copy_notification_code(id,&mut cmds);
    assert_eq!(cmds,vec![Cmd::CopyNotificationCode(id)]);
    assert!(!format!("{cmds:?}").contains("482761"));
    assert_eq!(h.app.notification_code_for_copy(id,29.9).as_deref(),Some("482761"));
    assert_eq!(h.app.notification_code_for_copy(id,30.0),None);
    assert!(h.app.notification_center.find(id).is_some(),"copy expiration retains the notification");
    assert_eq!(h.app.notification_code_for_copy(id,1.0),None,"expired secrets cannot return after a clock rewind");
}

#[test]
fn system_notice_code_masks_multiple_values_and_honors_normalized_short_lifetimes() {
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=connected();
    let id=receive(&mut h,"验证码 123456\n验证码 654321\n验证码 789012");
    let diagnostic=format!("{:?} {:?}",h.app.alerts,h.app.notification_center.find(id).unwrap().alert);
    for value in ["123456","654321","789012"] {assert!(!diagnostic.contains(value));}
    assert!(h.app.notification_code_for_copy(id,0.5).is_some(),"copy uses the existing detector's preferred code");
    for body in ["验证码 １２３４５６ 有效期为5秒", "验证码 1\u{200b}23456 有效期为5秒"] {
        let id=receive(&mut h,body);
        assert!(h.app.notification_code_for_copy(id,4.9).is_some());
        assert_eq!(h.app.notification_code_for_copy(id,5.0),None);
    }
}

#[test]
fn system_notice_code_never_returns_after_privacy_permission_or_reception_revocation() {
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    for mode in ["global","private","permission","master","app"] {
        let mut h=connected();let id=receive(&mut h,"验证码 482761");
        match mode {
            "global"=>h.app.settings.notification_preview=false,
            "private"=>h.app.set_notification_app_hide_preview("example.notification",true),
            "permission"=>h.app.settings.read_notifications=false,
            "master"=>h.app.settings.notifications=false,
            _=>h.app.notification_apps.items[0].2=false,
        }
        h.app.redact_notification_previews();
        assert_eq!(h.app.notification_code_for_copy(id,1.0),None,"{mode}");
        h.app.settings.notification_preview=true;h.app.settings.read_notifications=true;
        h.app.settings.notifications=true;h.app.notification_apps.items[0].2=true;
        h.app.set_notification_app_hide_preview("example.notification",false);
        assert_eq!(h.app.notification_code_for_copy(id,2.0),None,"{mode}: old code must not return");
        let next=receive(&mut h,"验证码 654321");
        assert_eq!(h.app.notification_code_for_copy(next,2.0).as_deref(),Some("654321"));
    }
}

#[test]
fn system_notice_code_disabled_preview_orders_and_deleted_records_cannot_copy() {
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=connected();h.app.settings.notification_preview=false;
    let hidden=receive(&mut h,"验证码 482761");
    assert_eq!(h.app.notification_code_for_copy(hidden,1.0),None);
    h.app.settings.notification_preview=true;
    let order=receive(&mut h,"订单号 123456，合计 23 元");
    assert_eq!(h.app.notification_code_for_copy(order,1.0),None);
    let id=receive(&mut h,"验证码 654321");
    let mut cmds=vec![];h.app.copy_notification_code(id,&mut cmds);
    assert_eq!(cmds,[Cmd::CopyNotificationCode(id)]);
    h.app.notification_center.remove(id);
    assert_eq!(h.app.notification_code_for_copy(id,1.0),None,"late commands cannot copy deleted records");
    let id=receive(&mut h,"验证码 789012");h.app.notification_center.clear();
    assert_eq!(h.app.notification_code_for_copy(id,1.0),None);
}

#[test]
fn system_notice_code_banner_exposes_one_copy_action_without_painting_the_value() {
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=connected();let id=receive(&mut h,"验证码 482761");
    for _ in 0..25 {h.frame(vec![]);}
    assert!(!h.shapes.iter().any(|s|matches!(&s.shape,eframe::egui::Shape::Text(t)if t.galley.text().contains("482761"))));
    let response=h.ctx.read_response(Id::new(("card",true,format!("notification-code-copy:{id}")))).expect("system code banner copy action");
    h.cmds.clear();h.click(response.interact_rect.center());
    assert!(h.cmds.contains(&Cmd::CopyNotificationCode(id)));
    assert!(!format!("{:?}",h.cmds).contains("482761"));
}

#[test]
fn notification_quiet_preserves_records_accounts_and_mail_without_replaying_delivery() {
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=connected();h.app.settings.wechat_notifications=true;
    h.app.pending.push(Cmd::Notify("old".into(),"old".into(),NotificationSound::System));
    h.app.set_notification_dnd(true);
    assert!(!h.app.pending.iter().any(|c|matches!(c,Cmd::Notify(..))));
    let first=receive(&mut h,"验证码 482761");
    let account=Unread{source:Messenger::Wechat,pid:42,window:77};
    h.app.receive_messenger_reminder(account);
    h.app.alert("待办到时间了","Read a report",TODO_PAGE,true);
    h.app.mail_code_alert("example@mail.test".into(),7,"验证码 654321".into());
    h.app.tick_alerts();
    assert!(h.app.alerts.is_empty() && h.app.notice.is_none() && h.app.hud_notice.is_none());
    assert!(h.app.notification_bell().is_none());
    assert!(!h.app.pending.iter().any(|c|matches!(c,Cmd::Notify(..))));
    assert_eq!(h.app.pending_messengers,[account]);
    assert_eq!(h.app.notification_center.entries.len(),4);
    assert!(h.app.notification_center.source_groups().iter().any(|g|g.0==SourceKey::Mail));
    h.app.open_notification_center();h.hover(H::local(200.0,300.0),0.8);
    super::image_task_ui_tests::optional_preview(&h,"notification-center-quiet-cn",None);
    assert!(h.app.notification_code_for_copy(first,1.0).is_some(),"manual center actions remain available in Quiet mode");
    let msg=h.app.notification_center.entries.iter().find(|e|e.alert.messenger()==Some(Messenger::Wechat)).unwrap().id;
    let mut cmds=vec![];h.app.open_notification_item(msg,&mut cmds);
    assert_eq!(cmds,[Cmd::ViewMessenger(account)]);
    h.app.notification_center.clear();assert_eq!(h.app.pending_messengers,[account]);
    let stored=std::fs::read_to_string(crate::model::config_dir().join("notification-center.json")).unwrap();
    assert!(!stored.contains("482761") && !stored.contains("Read a report"));
    assert!(crate::notification_center::State::load().dnd);
    h.app.set_notification_dnd(false);h.app.tick_alerts();
    assert!(h.app.notice.is_none() && h.app.alerts.is_empty());
    receive(&mut h,"A new notification after Quiet");assert_eq!(h.app.alerts.len(),1);
}

#[test]
fn notification_center_routes_legacy_bluetooth_records_to_devices_and_respects_disabled_workbench() {
    let _guard=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=connected();
    h.app.settings.visible_pages[crate::app::MAIL_PAGE]=false;
    h.app.alert("蓝牙设备","Example headphones · 已连接",crate::app::MAIL_PAGE,false);
    let id=h.app.notification_center.entries.front().unwrap().id;
    assert!(h.app.notification_item_actionable(id),"Bluetooth action does not depend on Mail");
    h.app.open_notification_item(id,&mut vec![]);
    assert_eq!(h.app.page(),crate::app::BLUETOOTH_PAGE);
    h.app.set_page_visible(crate::app::CONTROL_CENTER_PAGE,false);
    assert!(!h.app.open_notification_center());
    assert!(h.app.settings_open);
    assert_eq!(h.app.settings_tab,crate::extras::SETTINGS_TAB_CONTROL_CENTER);
}
