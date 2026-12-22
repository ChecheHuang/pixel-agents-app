//! 終端機鏡像的比對與量測工具（`scripts/term-fidelity` 用）：把錄好的串流餵給 server 真正用的
//! [`ScreenMirror`]，印出重連時會送給前端的畫面。
//!
//! 用法：
//! - `term_snapshot <stream.json>`：印出 JSON `{ data, cols, rows, feedMs, snapshotMs }`
//! - `term_snapshot hold <stream.json> <個數>`：開 N 個鏡像各自餵同一個串流，印 `ready` 後停 5 秒（給外面量記憶體）
//!
//! 串流格式：`{ "name", "cols", "rows", "events": [ {"t":"d","b64":…} | {"t":"r","cols","rows"} ] }`
//! （錄製開關 `PIXEL_AGENTS_TERMINAL_RECORD_DIR` 寫出的檔案也是這個格式；少了結尾 `]}` 的檔案會自己補上）。

use std::time::{Duration, Instant};

use base64::Engine as _;
use pixel_agents_server::terminal::mirror::ScreenMirror;
use pixel_agents_server::terminal::TerminalSize;
use serde_json::{json, Value};

/// hold 模式停多久讓外面量記憶體。
const HOLD_SECONDS: u64 = 5;

enum Event {
    Data(Vec<u8>),
    Resize(TerminalSize),
}

struct Stream {
    size: TerminalSize,
    events: Vec<Event>,
}

fn size_of(value: &Value) -> Result<TerminalSize, String> {
    let dimension = |key: &str| {
        value.get(key).and_then(Value::as_u64).and_then(|n| u16::try_from(n).ok()).ok_or(format!("缺少 {key}"))
    };
    Ok(TerminalSize { cols: dimension("cols")?, rows: dimension("rows")? })
}

fn load(path: &str) -> Result<Stream, String> {
    let text = std::fs::read_to_string(path).map_err(|error| format!("讀不到 {path}：{error}"))?;
    // 錄到一半（工坊當掉）的檔案少了結尾
    let root: Value = serde_json::from_str(&text)
        .or_else(|_| serde_json::from_str(&format!("{text}]}}")))
        .map_err(|error| format!("串流格式錯誤：{error}"))?;
    let events = root
        .get("events")
        .and_then(Value::as_array)
        .ok_or("缺少 events")?
        .iter()
        .map(|event| match event.get("t").and_then(Value::as_str) {
            Some("d") => {
                let b64 = event.get("b64").and_then(Value::as_str).ok_or("d 事件缺少 b64")?;
                base64::engine::general_purpose::STANDARD
                    .decode(b64)
                    .map(Event::Data)
                    .map_err(|error| format!("b64 錯誤：{error}"))
            }
            Some("r") => size_of(event).map(Event::Resize),
            other => Err(format!("不認得的事件 {other:?}")),
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Stream { size: size_of(&root)?, events })
}

/// 照順序餵資料與改大小，回傳鏡像與最後的大小。
fn replay(stream: &Stream) -> (ScreenMirror, TerminalSize) {
    let mut mirror = ScreenMirror::new(stream.size);
    let size = stream.events.iter().fold(stream.size, |size, event| match event {
        Event::Data(bytes) => {
            mirror.feed(bytes);
            size
        }
        Event::Resize(next) => {
            mirror.resize(*next);
            *next
        }
    });
    (mirror, size)
}

fn snapshot(path: &str) -> Result<(), String> {
    let stream = load(path)?;
    let feed_started = Instant::now();
    let (mirror, size) = replay(&stream);
    let feed_ms = feed_started.elapsed().as_secs_f64() * 1000.0;
    let snapshot_started = Instant::now();
    let data = mirror.serialize();
    let snapshot_ms = snapshot_started.elapsed().as_secs_f64() * 1000.0;
    println!(
        "{}",
        json!({ "data": data, "cols": size.cols, "rows": size.rows, "feedMs": feed_ms, "snapshotMs": snapshot_ms })
    );
    Ok(())
}

fn hold(path: &str, count: usize) -> Result<(), String> {
    let stream = load(path)?;
    let mirrors: Vec<ScreenMirror> = (0..count).map(|_| replay(&stream).0).collect();
    println!("ready {}", mirrors.len());
    std::thread::sleep(Duration::from_secs(HOLD_SECONDS));
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [_, "hold", path, count] => count.parse().map_err(|_| "個數要是整數".to_owned()).and_then(|n| hold(path, n)),
        [_, path] => snapshot(path),
        _ => Err("用法：term_snapshot <stream.json> | term_snapshot hold <stream.json> <個數>".to_owned()),
    };
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
