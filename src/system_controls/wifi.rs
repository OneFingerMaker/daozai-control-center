use super::{Network, Security};

pub(super) fn merge_network(networks: &mut Vec<Network>, item: Network) {
    if let Some(old) = networks.iter_mut().find(|old| {
        old.adapter == item.adapter && old.ssid == item.ssid && old.security == item.security
    }) {
        if !item.profile.is_empty() && (item.connected || old.profile.is_empty()) {
            old.profile = item.profile;
        }
        old.connected |= item.connected;
        old.signal = old.signal.max(item.signal);
    } else {
        networks.push(item);
    }
}
pub(super) fn completed(target: &Network, ssid: &[u8], profile: &str, reason: u32) -> Option<bool> {
    (target.ssid == ssid && target.profile == profile).then_some(reason == 0)
}

fn xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
pub fn profile(network: &Network, password: &str) -> Result<(String, String), String> {
    if network.ssid.is_empty() || network.ssid.len() > 32 {
        return Err("网络标识无效".into());
    }
    let hex = network
        .ssid
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<String>();
    let name = format!("Daozai-{hex}");
    let security=match network.security {
        Security::Open=>"<authEncryption><authentication>open</authentication><encryption>none</encryption><useOneX>false</useOneX></authEncryption>".into(),
        Security::Wpa2=>{
            let is_hex=password.len()==64&&password.bytes().all(|b|b.is_ascii_hexdigit());
            if !is_hex&&!(8..=63).contains(&password.len()){return Err(crate::tr!("WPA2 密码需为 8–63 字节，或 64 位十六进制密钥", "Use an 8–63 byte WPA2 passphrase or a 64-digit hexadecimal key").into());}
            if password.chars().any(char::is_control){return Err("密码不能包含控制字符".into());}
            format!("<authEncryption><authentication>WPA2PSK</authentication><encryption>AES</encryption><useOneX>false</useOneX></authEncryption><sharedKey><keyType>{}</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>",if is_hex{"networkKey"}else{"passPhrase"},xml(password))
        }
        Security::System=>return Err(crate::tr!("此网络需要在 Windows 中配置认证", "Configure this network's authentication in Windows").into()),
    };
    Ok((name.clone(),format!("<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{name}</name><SSIDConfig><SSID><hex>{hex}</hex></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>manual</connectionMode><MSM><security>{security}</security></MSM></WLANProfile>")))
}

#[cfg(windows)]
mod native {
    use super::*;
    use crate::system_controls::{
        win::{error, text, wide},
        Adapter, Wifi,
    };
    use std::{
        ffi::c_void,
        ptr,
        sync::{Condvar, Mutex},
        time::Duration,
    };
    use windows::{
        core::{GUID, PCWSTR},
        Win32::{Foundation::HANDLE, NetworkManagement::WiFi::*},
    };
    struct Session(HANDLE);
    impl Drop for Session {
        fn drop(&mut self) {
            unsafe {
                WlanCloseHandle(self.0, None);
            }
        }
    }
    struct Allocation(*mut c_void);
    impl Drop for Allocation {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WlanFreeMemory(self.0);
                }
            }
        }
    }
    fn check(code: u32) -> Result<(), String> {
        if code == 0 {
            Ok(())
        } else if code == 5 {
            Err(crate::tr!(
                "Wi-Fi 访问被拒绝。扫描需要位置权限，请在 Windows 位置设置中允许访问。",
                "Wi-Fi access denied. Allow location access in Windows location settings to scan."
            )
            .into())
        } else {
            Err(error(
                crate::tr!("Wi-Fi 操作失败", "Wi-Fi operation failed"),
                code,
            ))
        }
    }
    fn session() -> Result<Session, String> {
        let (mut version, mut handle) = (0, HANDLE::default());
        check(unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) })?;
        Ok(Session(handle))
    }
    fn guid(id: &str) -> Result<GUID, String> {
        u128::from_str_radix(id, 16)
            .map(GUID::from_u128)
            .map_err(|_| "无线网卡标识无效".into())
    }
    fn query<T: Copy>(s: &Session, id: &GUID, opcode: WLAN_INTF_OPCODE) -> Result<T, String> {
        let (mut size, mut data) = (0, ptr::null_mut());
        check(unsafe { WlanQueryInterface(s.0, id, opcode, None, &mut size, &mut data, None) })?;
        let allocation = Allocation(data);
        if allocation.0.is_null() || size < (std::mem::size_of::<T>() as u32) {
            return Err("无线网卡返回的数据不完整".into());
        }
        Ok(unsafe { ptr::read(allocation.0.cast::<T>()) })
    }
    fn radios(s: &Session, id: &GUID) -> Result<Vec<WLAN_PHY_RADIO_STATE>, String> {
        let (mut size, mut data) = (0, ptr::null_mut());
        check(unsafe {
            WlanQueryInterface(
                s.0,
                id,
                wlan_intf_opcode_radio_state,
                None,
                &mut size,
                &mut data,
                None,
            )
        })?;
        let allocation = Allocation(data);
        let offset = std::mem::offset_of!(WLAN_RADIO_STATE, PhyRadioState);
        if data.is_null() || (size as usize) < offset {
            return Err("无线电状态不完整".into());
        }
        let count = unsafe { ptr::read(data.cast::<u32>()) } as usize;
        if count > 64
            || (size as usize) < offset + count * std::mem::size_of::<WLAN_PHY_RADIO_STATE>()
        {
            return Err("无线电状态不完整".into());
        }
        let states = unsafe {
            std::slice::from_raw_parts(
                allocation
                    .0
                    .cast::<u8>()
                    .add(offset)
                    .cast::<WLAN_PHY_RADIO_STATE>(),
                count,
            )
        };
        Ok(states.to_vec())
    }
    pub fn read() -> Result<Wifi, String> {
        unsafe {
            let s = session()?;
            let mut list = ptr::null_mut();
            check(WlanEnumInterfaces(s.0, None, &mut list))?;
            let allocation = Allocation(list.cast());
            let mut result = Wifi::default();
            if allocation.0.is_null() {
                return Err("无线网卡列表为空".into());
            }
            let list = &*allocation.0.cast::<WLAN_INTERFACE_INFO_LIST>();
            for adapter in std::slice::from_raw_parts(
                list.InterfaceInfo.as_ptr(),
                list.dwNumberOfItems as usize,
            ) {
                let id = format!("{:032x}", adapter.InterfaceGuid.to_u128());
                let radios = radios(&s, &adapter.InterfaceGuid)?;
                let hardware_off = !radios.is_empty()
                    && radios
                        .iter()
                        .all(|r| r.dot11HardwareRadioState == dot11_radio_state_off);
                let enabled = radios.iter().any(|r| {
                    r.dot11SoftwareRadioState == dot11_radio_state_on
                        && r.dot11HardwareRadioState == dot11_radio_state_on
                });
                result.adapters.push(Adapter {
                    id: id.clone(),
                    name: text(&adapter.strInterfaceDescription),
                    enabled,
                    hardware_off,
                });
                if !enabled {
                    continue;
                }
                let mut networks = ptr::null_mut();
                if let Err(error) = check(WlanGetAvailableNetworkList(
                    s.0,
                    &adapter.InterfaceGuid,
                    0,
                    None,
                    &mut networks,
                )) {
                    result.note = error;
                    continue;
                }
                let owned = Allocation(networks.cast());
                if owned.0.is_null() {
                    return Err("网络列表为空".into());
                }
                let networks = &*owned.0.cast::<WLAN_AVAILABLE_NETWORK_LIST>();
                for n in std::slice::from_raw_parts(
                    networks.Network.as_ptr(),
                    networks.dwNumberOfItems as usize,
                ) {
                    let ssid =
                        n.dot11Ssid.ucSSID[..(n.dot11Ssid.uSSIDLength as usize).min(32)].to_vec();
                    if ssid.is_empty() || n.dot11BssType != dot11_BSS_type_infrastructure {
                        continue;
                    }
                    let name = String::from_utf8_lossy(&ssid)
                        .chars()
                        .map(|c| if c.is_control() { '�' } else { c })
                        .collect();
                    let security = if !n.bSecurityEnabled.as_bool() {
                        Security::Open
                    } else if n.dot11DefaultAuthAlgorithm == DOT11_AUTH_ALGO_RSNA_PSK
                        && n.dot11DefaultCipherAlgorithm == DOT11_CIPHER_ALGO_CCMP
                    {
                        Security::Wpa2
                    } else {
                        Security::System
                    };
                    let item = Network {
                        adapter: id.clone(),
                        ssid,
                        name,
                        signal: n.wlanSignalQuality.min(100),
                        profile: text(&n.strProfileName),
                        connected: n.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
                        security,
                    };
                    merge_network(&mut result.networks, item);
                }
            }
            result
                .networks
                .sort_by_key(|n| (std::cmp::Reverse(n.connected), std::cmp::Reverse(n.signal)));
            Ok(result)
        }
    }
    struct Notice {
        id: GUID,
        success: u32,
        failure: u32,
        network: Option<Network>,
        temporary: bool,
        result: Mutex<Option<bool>>,
        wake: Condvar,
    }
    unsafe extern "system" fn callback(data: *mut L2_NOTIFICATION_DATA, context: *mut c_void) {
        if data.is_null() || context.is_null() {
            return;
        }
        let data = &*data;
        let wait = &*context.cast::<Notice>();
        if data.InterfaceGuid != wait.id || data.NotificationSource != WLAN_NOTIFICATION_SOURCE_ACM
        {
            return;
        }
        let value = if data.NotificationCode == wait.success {
            if let Some(target) = &wait.network {
                let prefix = std::mem::offset_of!(WLAN_CONNECTION_NOTIFICATION_DATA, strProfileXml);
                if data.pData.is_null() || (data.dwDataSize as usize) < prefix {
                    return;
                }
                let mut connection = WLAN_CONNECTION_NOTIFICATION_DATA::default();
                ptr::copy_nonoverlapping(
                    data.pData.cast::<u8>(),
                    (&mut connection as *mut WLAN_CONNECTION_NOTIFICATION_DATA).cast::<u8>(),
                    prefix,
                );
                let ssid = connection.dot11Ssid;
                if connection.wlanConnectionMode
                    != if wait.temporary {
                        wlan_connection_mode_temporary_profile
                    } else {
                        wlan_connection_mode_profile
                    }
                {
                    return;
                }
                completed(
                    target,
                    &ssid.ucSSID[..ssid.uSSIDLength.min(32) as usize],
                    &text(&connection.strProfileName),
                    connection.wlanReasonCode,
                )
            } else {
                Some(true)
            }
        } else if data.NotificationCode == wait.failure {
            Some(false)
        } else {
            None
        };
        if let Some(value) = value {
            if let Ok(mut result) = wait.result.lock() {
                *result = Some(value);
                wait.wake.notify_one();
            }
        }
    }
    struct Registered<'a> {
        session: &'a Session,
        notice: std::mem::ManuallyDrop<Box<Notice>>,
    }
    impl Drop for Registered<'_> {
        fn drop(&mut self) {
            unsafe {
                let code = WlanRegisterNotification(
                    self.session.0,
                    WLAN_NOTIFICATION_SOURCE_NONE,
                    true,
                    None,
                    None,
                    None,
                    None,
                );
                // 成功注销会等待回调结束。RPC 注销失败时保留上下文至进程退出，避免迟到回调访问已释放内存。
                if code == 0 {
                    std::mem::ManuallyDrop::drop(&mut self.notice);
                }
            }
        }
    }
    fn wait(
        s: &Session,
        id: GUID,
        success: u32,
        failure: u32,
        network: Option<(&Network, bool)>,
        action: impl FnOnce() -> Result<(), String>,
    ) -> Result<bool, String> {
        let notice = Box::new(Notice {
            id,
            success,
            failure,
            network: network.map(|(n, _)| n.clone()),
            temporary: network.is_some_and(|(_, temporary)| temporary),
            result: Mutex::new(None),
            wake: Condvar::new(),
        });
        check(unsafe {
            WlanRegisterNotification(
                s.0,
                WLAN_NOTIFICATION_SOURCE_ACM,
                true,
                Some(callback),
                Some((&*notice as *const Notice).cast()),
                None,
                None,
            )
        })?;
        let registered = Registered {
            session: s,
            notice: std::mem::ManuallyDrop::new(notice),
        };
        action()?;
        let guard = registered
            .notice
            .result
            .lock()
            .map_err(|_| "Wi-Fi 通知异常")?;
        let (result, _) = registered
            .notice
            .wake
            .wait_timeout_while(guard, Duration::from_secs(15), |v| v.is_none())
            .map_err(|_| "Wi-Fi 通知异常")?;
        match *result {
            Some(true) => Ok(true),
            Some(false) => Err(crate::tr!(
                "Wi-Fi 操作未成功，请检查信号、密码或系统网络设置",
                "Wi-Fi operation failed. Check the signal, password, or Windows network settings."
            )
            .into()),
            None => Ok(false),
        }
    }
    pub fn scan(id: &str) -> Result<(), String> {
        let s = session()?;
        let id = guid(id)?;
        if wait(
            &s,
            id,
            wlan_notification_acm_scan_complete.0 as u32,
            wlan_notification_acm_scan_fail.0 as u32,
            None,
            || check(unsafe { WlanScan(s.0, &id, None, None, None) }),
        )? {
            Ok(())
        } else {
            Err("扫描超时，请刷新确认当前状态".into())
        }
    }
    pub fn radio(id: &str, enabled: bool) -> Result<(), String> {
        let s = session()?;
        let id = guid(id)?;
        let radios = radios(&s, &id)?;
        if radios.is_empty() {
            return Err("无线网卡没有可用的无线电设备".into());
        }
        if enabled
            && radios
                .iter()
                .all(|r| r.dot11HardwareRadioState == dot11_radio_state_off)
        {
            return Err(crate::tr!(
                "无线硬件开关已关闭，请检查飞行模式或物理开关",
                "The hardware radio is off. Check airplane mode or the hardware switch."
            )
            .into());
        }
        for radio in &radios {
            let update = WLAN_PHY_RADIO_STATE {
                dwPhyIndex: radio.dwPhyIndex,
                dot11SoftwareRadioState: if enabled {
                    dot11_radio_state_on
                } else {
                    dot11_radio_state_off
                },
                dot11HardwareRadioState: dot11_radio_state_unknown,
            };
            check(unsafe {
                WlanSetInterface(
                    s.0,
                    &id,
                    wlan_intf_opcode_radio_state,
                    std::mem::size_of::<WLAN_PHY_RADIO_STATE>() as u32,
                    (&update as *const WLAN_PHY_RADIO_STATE).cast(),
                    None,
                )
            })?;
        }
        Ok(())
    }
    pub fn disconnect(id: &str) -> Result<(), String> {
        let s = session()?;
        let id = guid(id)?;
        wait(
            &s,
            id,
            wlan_notification_acm_disconnected.0 as u32,
            u32::MAX,
            None,
            || check(unsafe { WlanDisconnect(s.0, &id, None) }),
        )?;
        let state: WLAN_INTERFACE_STATE = query(&s, &id, wlan_intf_opcode_interface_state)?;
        if state == wlan_interface_state_disconnected {
            Ok(())
        } else {
            Err("尚未断开，请刷新确认当前状态".into())
        }
    }
    pub fn connect(network: &Network, password: &str) -> Result<(), String> {
        let s = session()?;
        let id = guid(&network.adapter)?;
        // 新网络先临时连接；密码错误时不把失败凭据留在 Windows。
        let mut target = network.clone();
        let temporary = if network.profile.is_empty() {
            let (name, xml) = super::profile(network, password)?;
            let unique = format!(
                "{name}-{:032x}",
                GUID::new().map_err(|e| e.to_string())?.to_u128()
            );
            target.profile = unique.clone();
            Some(xml.replacen(
                &format!("<name>{name}</name>"),
                &format!("<name>{unique}</name>"),
                1,
            ))
        } else {
            None
        };
        let profile = wide(temporary.as_deref().unwrap_or(&network.profile));
        let params = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: if temporary.is_some() {
                wlan_connection_mode_temporary_profile
            } else {
                wlan_connection_mode_profile
            },
            strProfile: PCWSTR(profile.as_ptr()),
            dot11BssType: dot11_BSS_type_infrastructure,
            ..Default::default()
        };
        // attempt_fail 只是中间尝试；仅 connection_complete 的 reason code 是最终结论。
        wait(
            &s,
            id,
            wlan_notification_acm_connection_complete.0 as u32,
            u32::MAX,
            Some((&target, temporary.is_some())),
            || check(unsafe { WlanConnect(s.0, &id, &params, None) }),
        )?;
        let state: WLAN_CONNECTION_ATTRIBUTES =
            query(&s, &id, wlan_intf_opcode_current_connection)?;
        let current = &state.wlanAssociationAttributes.dot11Ssid;
        let attributes = &state.wlanSecurityAttributes;
        let security_matches = temporary.is_none()
            || match network.security {
                Security::Open => {
                    !attributes.bSecurityEnabled.as_bool()
                        && attributes.dot11AuthAlgorithm == DOT11_AUTH_ALGO_80211_OPEN
                        && attributes.dot11CipherAlgorithm == DOT11_CIPHER_ALGO_NONE
                }
                Security::Wpa2 => {
                    attributes.bSecurityEnabled.as_bool()
                        && !attributes.bOneXEnabled.as_bool()
                        && attributes.dot11AuthAlgorithm == DOT11_AUTH_ALGO_RSNA_PSK
                        && attributes.dot11CipherAlgorithm == DOT11_CIPHER_ALGO_CCMP
                }
                Security::System => false,
            };
        if state.isState != wlan_interface_state_connected
            || current.ucSSID[..current.uSSIDLength.min(32) as usize] != network.ssid
            || state.wlanConnectionMode != params.wlanConnectionMode
            || text(&state.strProfileName) != target.profile
            || !security_matches
        {
            return Err("连接目标发生变化，请刷新确认".into());
        }
        if temporary.is_some() {
            let mut reason = 0;
            let code = unsafe {
                WlanSetProfile(
                    s.0,
                    &id,
                    WLAN_PROFILE_USER,
                    PCWSTR(profile.as_ptr()),
                    PCWSTR::null(),
                    false,
                    None,
                    &mut reason,
                )
            };
            if code != 0 {
                return Err(format!(
                    "已连接，但保存凭据失败；刷新可确认连接：{}",
                    error("Wi-Fi", code)
                ));
            }
        }
        Ok(())
    }
}
#[cfg(windows)]
pub use native::{connect, disconnect, radio, read, scan};
