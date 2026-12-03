//! WASAPI render-endpoint loopback, never the microphone. The capture thread
//! downmixes the real native mix and resamples to 16 kHz PCM for whisper.cpp.
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::SyncSender,
    },
    time::Duration,
};
pub(super) enum AudioEvent {
    Status(String),
    Segment(Vec<i16>),
}

pub(super) fn capture(
    seconds: u32,
    cancel: &AtomicBool,
    sender: &SyncSender<AudioEvent>,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        win::capture(seconds, cancel, sender)
    }
    #[cfg(not(windows))]
    {
        let _ = (seconds, cancel, sender);
        Err("系统声音字幕采集目前仅支持 Windows；不会改用麦克风".into())
    }
}
pub(super) fn wav_bytes(samples: &[i16]) -> Result<Vec<u8>, String> {
    if samples.is_empty() || samples.len() > 16_000 * 12 {
        return Err("本段音频长度无效".into());
    }
    let bytes = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&16_000u32.to_le_bytes());
    out.extend_from_slice(&32_000u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    Ok(out)
}

struct Resampler {
    source_index: u64,
    next: f64,
    step: f64,
    previous: f32,
}
impl Resampler {
    fn new(rate: u32) -> Result<Self, String> {
        if !(8_000..=384_000).contains(&rate) {
            return Err("默认输出设备的采样率不支持系统字幕".into());
        }
        Ok(Self {
            source_index: 0,
            next: 0.0,
            step: f64::from(rate) / 16_000.0,
            previous: 0.0,
        })
    }
    fn push(&mut self, value: f32, out: &mut Vec<i16>) {
        let value = if value.is_finite() {
            value.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        if self.source_index == 0 {
            out.push((value * 32767.0) as i16);
            self.next = self.step;
        } else {
            while self.next <= self.source_index as f64 {
                let fraction = (self.next - (self.source_index - 1) as f64).clamp(0.0, 1.0) as f32;
                let value = self.previous + (value - self.previous) * fraction;
                out.push((value * 32767.0).round() as i16);
                self.next += self.step;
            }
        }
        self.previous = value;
        self.source_index += 1;
    }
}
fn audible(samples: &[i16]) -> bool {
    if samples.is_empty() {
        return false;
    }
    let energy = samples
        .iter()
        .map(|v| {
            let v = f64::from(*v) / 32768.0;
            v * v
        })
        .sum::<f64>()
        / samples.len() as f64;
    energy.sqrt() > 0.0015
}

#[cfg(windows)]
mod win {
    use super::*;
    use windows::{
        core::GUID,
        Win32::{Media::Audio::*, System::Com::*},
    };
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }
    struct Mix(*mut WAVEFORMATEX);
    impl Drop for Mix {
        fn drop(&mut self) {
            unsafe {
                CoTaskMemFree(Some(self.0.cast()));
            }
        }
    }
    struct Stop(IAudioClient);
    impl Drop for Stop {
        fn drop(&mut self) {
            unsafe {
                let _ = self.0.Stop();
            }
        }
    }
    #[derive(Clone, Copy)]
    enum Encoding {
        Float32,
        Float64,
        Pcm8,
        Pcm16,
        Pcm24,
        Pcm32,
    }
    fn sample(bytes: &[u8], encoding: Encoding) -> f32 {
        match encoding {
            Encoding::Float32 => f32::from_le_bytes(bytes[..4].try_into().unwrap()),
            Encoding::Float64 => f64::from_le_bytes(bytes[..8].try_into().unwrap()) as f32,
            Encoding::Pcm8 => (f32::from(bytes[0]) - 128.0) / 128.0,
            Encoding::Pcm16 => {
                f32::from(i16::from_le_bytes(bytes[..2].try_into().unwrap())) / 32768.0
            }
            Encoding::Pcm24 => {
                let value = i32::from_le_bytes([0, bytes[0], bytes[1], bytes[2]]);
                value as f32 / 2147483648.0
            }
            Encoding::Pcm32 => {
                i32::from_le_bytes(bytes[..4].try_into().unwrap()) as f32 / 2147483648.0
            }
        }
    }
    fn endpoint_id(device: &IMMDevice) -> Result<String, String> {
        let id = unsafe { device.GetId() }.map_err(|_| "无法确认默认播放设备".to_owned())?;
        let result = unsafe { id.to_string() }.map_err(|_| "默认播放设备标识无效".to_owned());
        unsafe {
            CoTaskMemFree(Some(id.0.cast()));
        }
        result
    }
    fn encoding(format: *const WAVEFORMATEX) -> Result<Encoding, String> {
        let base = unsafe { std::ptr::read_unaligned(format) };
        let mut tag = base.wFormatTag;
        if tag == 0xfffe {
            if base.cbSize < 22 {
                return Err("音频扩展格式无效".into());
            }
            let ext = unsafe { std::ptr::read_unaligned(format.cast::<WAVEFORMATEXTENSIBLE>()) };
            let subtype = ext.SubFormat;
            tag = if subtype == GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71) {
                3
            } else if subtype == GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71) {
                1
            } else {
                return Err("默认播放设备使用了不支持的音频格式".into());
            };
        }
        match (tag, base.wBitsPerSample) {
            (3, 32) => Ok(Encoding::Float32),
            (3, 64) => Ok(Encoding::Float64),
            (1, 8) => Ok(Encoding::Pcm8),
            (1, 16) => Ok(Encoding::Pcm16),
            (1, 24) => Ok(Encoding::Pcm24),
            (1, 32) => Ok(Encoding::Pcm32),
            _ => Err("默认播放设备的 PCM 格式不支持系统字幕".into()),
        }
    }
    pub(super) fn capture(
        seconds: u32,
        cancel: &AtomicBool,
        sender: &SyncSender<AudioEvent>,
    ) -> Result<(), String> {
        if cancel.load(Ordering::Acquire) {
            return Ok(());
        }
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .map_err(|_| "无法初始化系统音频采集".to_owned())?;
        }
        let _com = Com;
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                .map_err(|_| "无法访问 Windows 音频设备".to_owned())?;
        // Render endpoint + LOOPBACK is deliberate: no microphone path exists.
        let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
            .map_err(|_| "没有可用的默认播放设备，请连接耳机或扬声器".to_owned())?;
        let original_endpoint = endpoint_id(&device)?;
        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }
            .map_err(|_| "默认播放设备不支持系统声音采集".to_owned())?;
        let format = Mix(unsafe { client.GetMixFormat() }
            .map_err(|_| "无法读取默认播放设备音频格式".to_owned())?);
        let base = unsafe { std::ptr::read_unaligned(format.0) };
        let channels = usize::from(base.nChannels);
        let stride = usize::from(base.nBlockAlign);
        let bytes = usize::from(base.wBitsPerSample) / 8;
        if channels == 0 || channels > 32 || bytes == 0 || stride < channels * bytes {
            return Err("默认输出设备的声道布局不支持系统字幕".into());
        }
        let encoding = encoding(format.0)?;
        let mut resampler = Resampler::new(base.nSamplesPerSec)?;
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                1_000_000,
                0,
                format.0,
                None,
            )
        }
        .map_err(|_| "无法启动 WASAPI 系统声音采集；请检查设备或独占播放设置".to_owned())?;
        let capture: IAudioCaptureClient =
            unsafe { client.GetService() }.map_err(|_| "无法获得系统声音采集通道".to_owned())?;
        unsafe { client.Start() }.map_err(|_| "无法开始系统声音采集".to_owned())?;
        let _stop = Stop(client);
        let _ = sender.try_send(AudioEvent::Status(
            "正在监听默认播放设备；等待有声片段，本机识别日语".into(),
        ));
        let target = seconds as usize * 16_000;
        let mut samples = Vec::with_capacity(target + 4000);
        let mut dropped = 0u32;
        let mut device_checked = std::time::Instant::now();
        while !cancel.load(Ordering::Acquire) {
            if device_checked.elapsed() >= Duration::from_secs(1) {
                let current = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
                    .map_err(|_| "默认播放设备已断开，已停止字幕；请重新开始".to_owned())?;
                if endpoint_id(&current)? != original_endpoint {
                    return Err("默认播放设备已切换，已停止字幕；请重新开始以采集新设备".into());
                }
                device_checked = std::time::Instant::now();
            }
            let mut packet = unsafe { capture.GetNextPacketSize() }
                .map_err(|_| "系统声音设备已变化或断开，请重新开始字幕".to_owned())?;
            while packet > 0 && !cancel.load(Ordering::Acquire) {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                unsafe { capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None) }
                    .map_err(|_| "读取系统声音失败，已停止采集".to_owned())?;
                let result = (|| {
                    if frames > base.nSamplesPerSec * 2 {
                        return Err("系统声音缓冲区超出限制".to_owned());
                    }
                    if flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0 {
                        samples.clear();
                    }
                    let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                    if !silent && data.is_null() {
                        return Err("系统声音返回了无效缓冲区".into());
                    }
                    let pcm = if silent {
                        &[][..]
                    } else {
                        unsafe { std::slice::from_raw_parts(data, frames as usize * stride) }
                    };
                    for index in 0..frames as usize {
                        if cancel.load(Ordering::Acquire) {
                            break;
                        }
                        let value = if silent {
                            0.0
                        } else {
                            let frame = &pcm[index * stride..(index + 1) * stride];
                            (0..channels)
                                .map(|channel| sample(&frame[channel * bytes..], encoding))
                                .sum::<f32>()
                                / channels as f32
                        };
                        resampler.push(value, &mut samples);
                        if samples.len() >= target {
                            let segment =
                                std::mem::replace(&mut samples, Vec::with_capacity(target + 4000));
                            if audible(&segment) {
                                match sender.try_send(AudioEvent::Segment(segment)) {
                                    Ok(()) => {
                                        if dropped > 0 {
                                            let _ = sender.try_send(AudioEvent::Status(format!(
                                                "识别速度不足，已跳过 {dropped} 段以限制积压"
                                            )));
                                            dropped = 0;
                                        }
                                    }
                                    Err(std::sync::mpsc::TrySendError::Full(_)) => {
                                        dropped = dropped.saturating_add(1)
                                    }
                                    Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                                        return Ok(())
                                    }
                                }
                            }
                        }
                    }
                    Ok(())
                })();
                unsafe { capture.ReleaseBuffer(frames) }
                    .map_err(|_| "释放系统声音缓冲区失败".to_owned())?;
                result?;
                packet = unsafe { capture.GetNextPacketSize() }
                    .map_err(|_| "系统声音设备已变化或断开，请重新开始字幕".to_owned())?;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subtitles_audio_wav_is_real_mono_16khz_pcm() {
        let bytes = wav_bytes(&[0, i16::MAX, i16::MIN]).unwrap();
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(&bytes[8..16], b"WAVEfmt ");
        assert_eq!(
            u32::from_le_bytes(bytes[24..28].try_into().unwrap()),
            16_000
        );
        assert_eq!(u16::from_le_bytes(bytes[22..24].try_into().unwrap()), 1);
        assert_eq!(&bytes[44..], [0, 0, 255, 127, 0, 128]);
        assert!(wav_bytes(&[]).is_err());
    }
    #[test]
    fn subtitles_audio_resampler_handles_native_rates_and_silence_without_fabrication() {
        let mut r = Resampler::new(48_000).unwrap();
        let mut out = Vec::new();
        for _ in 0..48_000 {
            r.push(0.25, &mut out);
        }
        assert!((out.len() as i64 - 16_000).abs() <= 1);
        assert!(audible(&out));
        let silent = vec![0; 16000];
        assert!(!audible(&silent));
        assert!(Resampler::new(0).is_err());
    }
    #[test]
    fn subtitles_audio_resampler_sanitizes_invalid_samples() {
        let mut r = Resampler::new(16_000).unwrap();
        let mut out = Vec::new();
        r.push(f32::NAN, &mut out);
        r.push(f32::INFINITY, &mut out);
        r.push(2.0, &mut out);
        assert_eq!(out, vec![0, 0, 32767]);
    }
}
