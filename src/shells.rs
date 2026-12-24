//! 終端機面板的後端（前端見 shell-panel.js）：檔案／Git 模式下，終端機區除了 Claude 之外還可以多開幾個普通 shell。
//! 這些 shell 不是辦公室角色，不經過 pixel-agents：這裡直接開 PTY（Windows 是 ConPTY）跑 shell，
//! 輸出用 `shell-data` 事件只送給主視窗（base64，PTY 的輸出可能把一個中文字切成兩半，不能當成字串送；8ms 內的輸出合併成一包），結束時送 `shell-exit`。

use base64::Engine;
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{Read, Write},
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
};
use tauri::{AppHandle, Emitter};

#[path = "shell_choice.rs"]
pub mod shell_choice;

const DATA_EVENT: &str = "shell-data";
const EXIT_EVENT: &str = "shell-exit";
const READ_BUFFER_BYTES: usize = 16 * 1024;
/// 同時最多開幾個，免得失控一直開
const MAX_SHELLS: usize = 24;
const MIN_COLS: u16 = 2;
const MIN_ROWS: u16 = 1;
/// 一次寫進 shell 的上限（貼上很長的文字也夠用）
const MAX_WRITE_BYTES: usize = 1024 * 1024;

struct Shell {
    master: Box<dyn MasterPty + Send>,
    // 各自一把鎖：寫入可能卡住（子程序不讀輸入），不能讓它扣著全域的 SHELLS 鎖
    writer: std::sync::Arc<Mutex<Box<dyn Write + Send>>>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

static SHELLS: Mutex<Option<HashMap<u64, Shell>>> = Mutex::new(None);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn with_shells<T>(f: impl FnOnce(&mut HashMap<u64, Shell>) -> T) -> Result<T, String> {
    let mut shells = SHELLS.lock().map_err(|e| e.to_string())?;
    Ok(f(shells.get_or_insert_with(HashMap::new)))
}

fn size_of(cols: u16, rows: u16) -> PtySize {
    PtySize { cols: cols.max(MIN_COLS), rows: rows.max(MIN_ROWS), pixel_width: 0, pixel_height: 0 }
}

/// 合併輸出：等一小段時間把陸續讀到的都收進來再送，大量輸出（npm install、log）時不必每 16KB 就送一次
const BATCH_WINDOW: std::time::Duration = std::time::Duration::from_millis(8);
/// 一包最多多大：太大的話畫面要等比較久才看到
const MAX_BATCH_BYTES: usize = 256 * 1024;

struct Batch<'a> {
    first: Vec<u8>,
    received: &'a std::sync::mpsc::Receiver<Vec<u8>>,
}

fn collect_batch(Batch { first, received }: Batch) -> Vec<u8> {
    let deadline = std::time::Instant::now() + BATCH_WINDOW;
    let mut batch = first;
    while batch.len() < MAX_BATCH_BYTES {
        let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) else {
            break;
        };
        match received.recv_timeout(left) {
            Ok(more) => batch.extend_from_slice(&more),
            Err(_) => break,
        }
    }
    batch
}

/// 分頁上顯示的名字：執行檔的檔名去掉副檔名（bash、pwsh、zsh…）
fn display_name(program: &std::path::Path) -> String {
    program.file_stem().and_then(|stem| stem.to_str()).unwrap_or("shell").to_string()
}

/// 在 dir 開一個 shell，回傳 { id, name }。輸出與結束都用事件通知
#[tauri::command]
pub async fn shell_open(app: AppHandle, dir: String, cols: u16, rows: u16) -> Result<Value, String> {
    let directory = PathBuf::from(&dir);
    if !directory.is_dir() {
        return Err(format!("找不到資料夾：{dir}"));
    }
    if with_shells(|shells| shells.len())? >= MAX_SHELLS {
        return Err(format!("最多同時開 {MAX_SHELLS} 個終端機"));
    }
    let (program, args) = shell_choice::find_shell();
    let pair = native_pty_system().openpty(size_of(cols, rows)).map_err(|e| format!("開不了終端機：{e}"))?;
    let mut command = CommandBuilder::new(&program);
    command.args(&args);
    command.cwd(&directory);
    command.env("TERM", "xterm-256color");
    let mut child = pair.slave.spawn_command(command).map_err(|e| format!("無法啟動 {}：{e}", program.display()))?;
    // slave 留著的話，shell 結束後讀的那一端等不到結尾
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    with_shells(|shells| shells.insert(id, Shell { master: pair.master, writer: std::sync::Arc::new(Mutex::new(writer)), killer: child.clone_killer() }))?;

    // 讀輸出的執行緒只管讀；另一條把一小段時間內的輸出合併成一包，只送給主視窗（emit 會廣播給每個 webview，包括內建瀏覽器的分頁）
    let (chunks, received) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut buffer = vec![0u8; READ_BUFFER_BYTES];
        while let Ok(count) = reader.read(&mut buffer) {
            if count == 0 || chunks.send(buffer[..count].to_vec()).is_err() {
                break;
            }
        }
    });
    let output = app.clone();
    std::thread::spawn(move || {
        while let Ok(first) = received.recv() {
            let batch = collect_batch(Batch { first, received: &received });
            let data = base64::engine::general_purpose::STANDARD.encode(&batch);
            let _ = output.emit_to(crate::MAIN_WINDOW, DATA_EVENT, json!({ "id": id, "data": data }));
        }
    });
    std::thread::spawn(move || {
        let code = child.wait().ok().map(|status| status.exit_code());
        // 把 PTY 放掉，讀輸出的那條執行緒才會結束（Windows 的 ConPTY 不會自己送結尾）
        let _ = with_shells(|shells| shells.remove(&id));
        let _ = app.emit(EXIT_EVENT, json!({ "id": id, "code": code }));
    });
    Ok(json!({ "id": id, "name": display_name(&program) }))
}

/// 鍵盤輸入、貼上的文字
#[tauri::command]
pub async fn shell_write(id: u64, data: String) -> Result<(), String> {
    if data.len() > MAX_WRITE_BYTES {
        return Err("一次貼太多了".to_string());
    }
    let writer = with_shells(|shells| shells.get(&id).map(|shell| shell.writer.clone()))?.ok_or("這個終端機已經結束了")?;
    // 寫入放到背景執行緒：子程序不讀輸入時會卡住，不能卡住畫面
    tauri::async_runtime::spawn_blocking(move || {
        let mut writer = writer.lock().map_err(|e| e.to_string())?;
        writer.write_all(data.as_bytes()).and_then(|()| writer.flush()).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 面板大小變了：通知 shell 新的欄列數
#[tauri::command]
pub fn shell_resize(id: u64, cols: u16, rows: u16) -> Result<(), String> {
    with_shells(|shells| match shells.get(&id) {
        Some(shell) => shell.master.resize(size_of(cols, rows)).map_err(|e| e.to_string()),
        // 已經結束的不算錯（前端可能剛好在它結束的瞬間調整大小）
        None => Ok(()),
    })?
}

/// 關掉分頁：結束 shell 並放掉 PTY
#[tauri::command]
pub fn shell_close(id: u64) -> Result<(), String> {
    let shell = with_shells(|shells| shells.remove(&id))?;
    if let Some(mut shell) = shell {
        let _ = shell.killer.kill();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_the_program_file() {
        assert_eq!(display_name(std::path::Path::new("C:/Program Files/Git/bin/bash.exe")), "bash");
        assert_eq!(display_name(std::path::Path::new("/bin/zsh")), "zsh");
    }

    #[test]
    fn size_never_goes_below_the_minimum() {
        let size = size_of(0, 0);
        assert_eq!((size.cols, size.rows), (MIN_COLS, MIN_ROWS));
    }

    #[test]
    fn unknown_shell_is_reported_on_write_but_ignored_on_resize() {
        assert!(tauri::async_runtime::block_on(shell_write(u64::MAX, "x".to_string())).is_err());
        assert!(shell_resize(u64::MAX, 80, 24).is_ok());
        assert!(shell_close(u64::MAX).is_ok());
    }
}
