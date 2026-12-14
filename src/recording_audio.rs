//! 錄影的聲音（Windows）：錄影時同時錄「系統音效」（WASAPI loopback：網頁播的影片、提示音，也會錄到其他程式的聲音）
//! 與「麥克風」（旁白），各存一個 WAV；停止時交給 recording.rs，由 ffmpeg 混進影片。
//! loopback 在沒有聲音時不送資料，照收到的直接寫會把空白擠掉、跟畫面對不上：
//! 每次收到資料時用「從錄影開始過了多久」算這段應該在第幾個取樣，落後就先補靜音（padding_frames）。
//! 要錄哪幾種由設定面板的兩個勾選決定（recording-audio.json），預設兩種都錄。

use std::path::PathBuf;
#[cfg(windows)]
use std::{
    fs::File,
    io::BufWriter,
    sync::{mpsc, Arc, Mutex},
    thread,
    time::Instant,
};

#[cfg(windows)]
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde_json::{json, Value};

const SETTINGS_FILE: &str = "recording-audio.json";
// 落後超過這麼久才補靜音（每次送來的資料本來就有幾十毫秒的誤差）
#[cfg_attr(not(windows), allow(dead_code))]
const GAP_TOLERANCE_SECS: f64 = 0.05;
#[cfg(windows)]
const START_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioSettings {
    pub system: bool,
    pub mic: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        AudioSettings { system: true, mic: true }
    }
}

fn settings_path() -> Option<PathBuf> {
    Some(crate::platform::app_dir()?.join(SETTINGS_FILE))
}

pub fn read_settings() -> AudioSettings {
    let saved: Option<Value> = settings_path().and_then(|path| std::fs::read_to_string(path).ok()).and_then(|text| serde_json::from_str(&text).ok());
    let defaults = AudioSettings::default();
    saved.map_or(defaults, |saved| AudioSettings {
        system: saved["system"].as_bool().unwrap_or(defaults.system),
        mic: saved["mic"].as_bool().unwrap_or(defaults.mic),
    })
}

/// 設定面板：錄影要錄哪些聲音
#[tauri::command]
pub fn recording_audio_settings() -> Value {
    let settings = read_settings();
    json!({ "system": settings.system, "mic": settings.mic })
}

#[tauri::command]
pub fn set_recording_audio_settings(system: bool, mic: bool) -> Result<(), String> {
    let path = settings_path().ok_or("找不到小程式資料夾")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, json!({ "system": system, "mic": mic }).to_string()).map_err(|e| e.to_string())
}

// ---- 純計算 ----

#[cfg_attr(not(windows), allow(dead_code))]
struct Timing {
    written_frames: u64,
    elapsed_secs: f64,
    sample_rate: u32,
    incoming_frames: u64,
}

#[cfg_attr(not(windows), allow(dead_code))]
/// 這包資料前面要補幾個靜音取樣（每聲道算一個 frame）：這包「應該開始」的位置比已經寫的多出一截才補
fn padding_frames(Timing { written_frames, elapsed_secs, sample_rate, incoming_frames }: Timing) -> u64 {
    let expected_start = elapsed_secs * f64::from(sample_rate) - incoming_frames as f64;
    let behind = expected_start - written_frames as f64;
    if behind > GAP_TOLERANCE_SECS * f64::from(sample_rate) {
        behind as u64
    } else {
        0
    }
}

// ---- 錄音 ----

#[cfg(windows)]
struct TrackState {
    writer: Option<hound::WavWriter<BufWriter<File>>>,
    written_frames: u64,
    channels: u16,
    sample_rate: u32,
}

#[cfg(windows)]
impl TrackState {
    fn push(&mut self, samples: impl ExactSizeIterator<Item = f32>, started: Instant) {
        let Some(writer) = self.writer.as_mut() else { return };
        let channels = u64::from(self.channels.max(1));
        let incoming_frames = samples.len() as u64 / channels;
        let pad = padding_frames(Timing { written_frames: self.written_frames, elapsed_secs: started.elapsed().as_secs_f64(), sample_rate: self.sample_rate, incoming_frames });
        for _ in 0..pad * channels {
            if writer.write_sample(0.0f32).is_err() {
                return;
            }
        }
        for sample in samples {
            if writer.write_sample(sample).is_err() {
                return;
            }
        }
        self.written_frames += pad + incoming_frames;
    }
}

#[cfg(windows)]
type Shared = Arc<Mutex<TrackState>>;

#[cfg(windows)]
fn build_stream(device: &cpal::Device, config: &cpal::SupportedStreamConfig, track: Shared, started: Instant) -> Result<cpal::Stream, String> {
    let stream_config = config.config();
    let on_error = |error| eprintln!("錄音出錯：{error}");
    let push = move |samples: Vec<f32>| {
        if let Ok(mut state) = track.lock() {
            state.push(samples.into_iter(), started);
        }
    };
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => device.build_input_stream::<f32, _, _>(stream_config, move |data, _| push(data.to_vec()), on_error, None),
        cpal::SampleFormat::I16 => device.build_input_stream::<i16, _, _>(stream_config, move |data, _| push(data.iter().map(|s| f32::from(*s) / 32768.0).collect()), on_error, None),
        cpal::SampleFormat::I32 => device.build_input_stream::<i32, _, _>(stream_config, move |data, _| push(data.iter().map(|s| *s as f32 / 2_147_483_648.0).collect()), on_error, None),
        cpal::SampleFormat::U16 => device.build_input_stream::<u16, _, _>(stream_config, move |data, _| push(data.iter().map(|s| (f32::from(*s) - 32768.0) / 32768.0).collect()), on_error, None),
        other => return Err(format!("不支援的音訊格式：{other}")),
    };
    stream.map_err(|e| e.to_string())
}

#[cfg(windows)]
/// 開一條錄音：裝置 → WAV 檔
fn open_track(device: &cpal::Device, config: cpal::SupportedStreamConfig, path: &PathBuf, started: Instant) -> Result<(cpal::Stream, Shared), String> {
    let spec = hound::WavSpec { channels: config.channels(), sample_rate: config.sample_rate(), bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let writer = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
    let track = Arc::new(Mutex::new(TrackState { writer: Some(writer), written_frames: 0, channels: config.channels(), sample_rate: config.sample_rate() }));
    let stream = build_stream(device, &config, track.clone(), started)?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, track))
}

#[cfg(windows)]
/// 錄好的聲音檔（有錄到東西的才列）
pub struct AudioRecorder {
    stop: mpsc::Sender<()>,
    done: thread::JoinHandle<Vec<PathBuf>>,
}

#[cfg(windows)]
impl AudioRecorder {
    /// 停止並把 WAV 收尾，回傳有內容的檔案
    pub fn finish(self) -> Vec<PathBuf> {
        let _ = self.stop.send(());
        self.done.join().unwrap_or_default()
    }
}

#[cfg(windows)]
pub struct StartAudio {
    pub dir: PathBuf,
    pub started: Instant,
    pub settings: AudioSettings,
}

#[cfg(windows)]
/// 開始錄聲音；兩種都關掉、或裝置都開不起來時回 None（影片照錄，只是沒聲音）。
/// cpal 的串流不能跨執行緒搬，所以開、錄、關都在同一條執行緒裡
pub fn start(StartAudio { dir, started, settings }: StartAudio) -> Option<AudioRecorder> {
    if !settings.system && !settings.mic {
        return None;
    }
    let (stop, stopped) = mpsc::channel::<()>();
    let (ready, is_ready) = mpsc::channel::<bool>();
    let done = thread::spawn(move || {
        let host = cpal::default_host();
        let sources = [
            (settings.system, "system.wav", host.default_output_device().and_then(|device| Some((device.default_output_config().ok()?, device)))),
            (settings.mic, "mic.wav", host.default_input_device().and_then(|device| Some((device.default_input_config().ok()?, device)))),
        ];
        let tracks: Vec<(cpal::Stream, Shared, PathBuf)> = sources
            .into_iter()
            .filter(|(is_on, _, _)| *is_on)
            .filter_map(|(_, name, found)| {
                let (config, device) = found?;
                let path = dir.join(name);
                // 輸出裝置當輸入開＝loopback（cpal 的 WASAPI 會自動切換）
                open_track(&device, config, &path, started).map_err(|error| eprintln!("{name} 開不起來：{error}")).ok().map(|(stream, track)| (stream, track, path))
            })
            .collect();
        let _ = ready.send(!tracks.is_empty());
        let _ = stopped.recv();
        tracks
            .into_iter()
            .filter_map(|(stream, track, path)| {
                drop(stream);
                let mut state = track.lock().ok()?;
                let has_audio = state.written_frames > 0;
                state.writer.take()?.finalize().ok()?;
                has_audio.then_some(path)
            })
            .collect()
    });
    match is_ready.recv_timeout(START_TIMEOUT) {
        Ok(true) => Some(AudioRecorder { stop, done }),
        _ => {
            let _ = stop.send(());
            let _ = done.join();
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_is_padded_only_when_clearly_behind() {
        let rate = 48_000;
        // 剛開始就準時到：不補
        assert_eq!(padding_frames(Timing { written_frames: 0, elapsed_secs: 0.01, sample_rate: rate, incoming_frames: 480 }), 0);
        // 安靜了 2 秒才有聲音（loopback 不送資料）：補上 2 秒左右
        let pad = padding_frames(Timing { written_frames: 48_000, elapsed_secs: 3.01, sample_rate: rate, incoming_frames: 480 });
        assert!((95_000..=97_000).contains(&pad), "{pad}");
        // 小小的抖動不補
        assert_eq!(padding_frames(Timing { written_frames: 48_000, elapsed_secs: 1.02, sample_rate: rate, incoming_frames: 480 }), 0);
    }
}
