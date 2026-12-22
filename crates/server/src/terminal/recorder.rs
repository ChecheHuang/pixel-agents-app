//! 開發用的開關：把一個 session 的 PTY 事件（輸出與改大小）錄成 `scripts/term-fidelity` 的串流格式，
//! 之後可以拿真的 Claude session 重播比對（`node scripts/term-fidelity/harness/compare.mjs`）。
//!
//! 設定環境變數 `PIXEL_AGENTS_TERMINAL_RECORD_DIR=<資料夾>` 才會錄；沒設時 [`record_dir_from_env`] 回 None，
//! 每個 session 只多一個 `Option` 判斷，不做任何事。
//!
//! 檔案格式：`{"name","cols","rows","events":[{"t":"d","b64":…}|{"t":"r","cols","rows"}]}`。邊錄邊寫：
//! 開頭先寫到 `"events":[`，每個事件附加一筆，session 結束時補上 `]}`。工坊當掉的話檔案會少結尾，
//! 比對工具讀檔時會自己補上。
//!
//! 錄下來的是終端機的完整輸出（可能含程式碼與祕密），只存在本機、只在開發時打開。

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use base64::Engine as _;

use crate::core::messages::AgentId;

use super::sessions::TerminalSize;

pub const RECORD_DIR_ENV: &str = "PIXEL_AGENTS_TERMINAL_RECORD_DIR";

/// 讀一次開關（沒設或是空字串＝關）。
pub fn record_dir_from_env() -> Option<PathBuf> {
    std::env::var_os(RECORD_DIR_ENV).filter(|value| !value.is_empty()).map(PathBuf::from)
}

pub struct StreamRecorder {
    out: BufWriter<File>,
    has_events: bool,
}

pub struct StartRecording<'a> {
    pub dir: &'a Path,
    pub agent_id: AgentId,
    pub size: TerminalSize,
    /// 檔名用的時間（ms），讓同一個 agent id 重開不會蓋掉舊檔。
    pub started_at_ms: u128,
}

/// 串流檔名：`agent-<id>-<時間>`。
pub fn stream_name(request: &StartRecording<'_>) -> String {
    format!("agent-{}-{}", request.agent_id, request.started_at_ms)
}

/// 串流檔開頭（純計算）。
pub fn stream_header(name: &str, size: TerminalSize) -> String {
    format!("{{\"name\":{},\"cols\":{},\"rows\":{},\"events\":[", serde_json::Value::from(name), size.cols, size.rows)
}

/// 一筆輸出事件（純計算）。
pub fn data_event(bytes: &[u8]) -> String {
    format!("{{\"t\":\"d\",\"b64\":\"{}\"}}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// 一筆改大小事件（純計算）。
pub fn resize_event(size: TerminalSize) -> String {
    format!("{{\"t\":\"r\",\"cols\":{},\"rows\":{}}}", size.cols, size.rows)
}

pub const STREAM_FOOTER: &str = "]}";

impl StreamRecorder {
    pub fn start(request: StartRecording<'_>) -> std::io::Result<Self> {
        std::fs::create_dir_all(request.dir)?;
        let name = stream_name(&request);
        let mut out = BufWriter::new(File::create(request.dir.join(format!("{name}.json")))?);
        out.write_all(stream_header(&name, request.size).as_bytes())?;
        out.flush()?;
        Ok(Self { out, has_events: false })
    }

    pub fn data(&mut self, bytes: &[u8]) {
        self.event(&data_event(bytes));
    }

    pub fn resize(&mut self, size: TerminalSize) {
        self.event(&resize_event(size));
    }

    pub fn finish(mut self) {
        if let Err(error) = self.out.write_all(STREAM_FOOTER.as_bytes()).and_then(|()| self.out.flush()) {
            eprintln!("[Pixel Agents] Terminal: 錄製檔結尾寫入失敗：{error}");
        }
    }

    fn event(&mut self, json: &str) {
        let separator: &[u8] = if self.has_events { b"," } else { b"" };
        self.has_events = true;
        // 每筆都 flush：開發用，寧可慢一點也要在工坊當掉時留下資料
        let written = self.out.write_all(separator).and_then(|()| self.out.write_all(json.as_bytes())).and_then(|()| self.out.flush());
        if let Err(error) = written {
            eprintln!("[Pixel Agents] Terminal: 錄製檔寫入失敗：{error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_harness_stream_format() {
        let dir = tempfile::tempdir().expect("暫存資料夾");
        let request = StartRecording {
            dir: dir.path(),
            agent_id: 7,
            size: TerminalSize { cols: 80, rows: 24 },
            started_at_ms: 1,
        };
        let mut recorder = StreamRecorder::start(request).expect("開檔");
        recorder.data("hi中".as_bytes());
        recorder.resize(TerminalSize { cols: 100, rows: 30 });
        recorder.finish();
        let text = std::fs::read_to_string(dir.path().join("agent-7-1.json")).expect("讀檔");
        let parsed: serde_json::Value = serde_json::from_str(&text).expect("合法 JSON");
        assert_eq!(
            parsed,
            serde_json::json!({
                "name": "agent-7-1", "cols": 80, "rows": 24,
                "events": [{"t":"d","b64":"aGnkuK0="},{"t":"r","cols":100,"rows":30}]
            })
        );
    }
}
