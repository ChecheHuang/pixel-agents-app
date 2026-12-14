//! LINE webhook 用的 Dev Tunnels 固定通道。跟「🔌 公開網址」的臨時通道（devtunnels.rs）不同：
//! - 用 `devtunnel create` 建一條有 id 的通道，網址固定是 https://名字-連接埠.地區.devtunnels.ms，存在 line.json 重複用；
//!   每次啟動把到期日往後延 30 天（Dev Tunnels 的上限），通道真的過期被刪了才建新的（新網址由 LINE API 自動設回後台）
//! - 標籤用 LINE_LABEL，不是 devtunnels.rs 的 APP_LABEL：那邊的清孤兒會刪掉「小程式標籤、沒有主機連著」的通道，
//!   小黑工作室沒開時這條也沒有主機，不能被當成孤兒
//! - 關掉時只結束 `devtunnel host`，不刪通道

use serde_json::Value;
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

use super::logic;
use crate::devtunnels;

const LINE_LABEL: &str = "pixel-agents-line";
const EXPIRATION: &str = "30d";
const READY_MARKER: &str = "Ready to accept connections";
const READY_TIMEOUT: Duration = Duration::from_secs(40);

fn run(args: &[&str]) -> Result<String, String> {
    let binary = devtunnels::find_binary().ok_or("沒有 devtunnel，請先在 LINE 設定裡登入 Dev Tunnels")?;
    let mut command = Command::new(binary);
    command.args(args).stdin(Stdio::null());
    let output = devtunnels::quiet(&mut command).output().map_err(|e| format!("無法執行 devtunnel：{e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        return Ok(stdout);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let reason = [stderr.trim(), stdout.trim()].into_iter().find(|text| !text.is_empty()).unwrap_or("沒有說原因");
    Err(format!("devtunnel {} 失敗：{reason}", args.first().copied().unwrap_or_default()))
}

/// `devtunnel create/show --json` 的結果（純計算）
fn tunnel_of(json_text: &str) -> Option<Value> {
    serde_json::from_str::<Value>(json_text.trim()).ok()?.get("tunnel").cloned()
}

fn has_port(tunnel: &Value, port: u16) -> bool {
    tunnel
        .get("ports")
        .and_then(Value::as_array)
        .is_some_and(|ports| ports.iter().any(|item| item.get("portNumber").and_then(Value::as_u64) == Some(u64::from(port))))
}

fn create() -> Result<String, String> {
    let output = run(&["create", "--allow-anonymous", "--expiration", EXPIRATION, "--labels", LINE_LABEL, "--json"])?;
    tunnel_of(&output)
        .and_then(|tunnel| tunnel.get("tunnelId")?.as_str().map(str::to_owned))
        .ok_or_else(|| format!("看不懂 devtunnel create 的結果：{}", output.trim()))
}

/// 舊通道還在就延長到期日；明確「找不到」才回 None（過期、被手動刪掉），其他錯誤（斷網、逾時、未登入）回 Err。
/// 不能把所有失敗都當成通道不見：短暫斷網就建新通道的話，網址會變、舊通道留在雲端
fn renew(id: &str) -> Result<Option<String>, String> {
    let error = match run(&["update", id, "--expiration", EXPIRATION, "--json"]) {
        Ok(_) => return Ok(Some(id.to_owned())),
        Err(error) => error,
    };
    if logic::is_tunnel_missing(&error) {
        return Ok(None);
    }
    // update 的錯誤訊息不一定有「找不到」字樣；再用 show 確認一次，show 也明確說找不到才算不存在
    match run(&["show", id, "--json"]) {
        Err(shown) if logic::is_tunnel_missing(&shown) => Ok(None),
        _ => Err(error),
    }
}

/// 確保有一條可用的固定通道、而且開了這個連接埠；回傳通道 id（可能是新建的）
pub fn ensure(Wanted { tunnel_id, port }: Wanted) -> Result<String, String> {
    let existing = tunnel_id.map(renew).transpose()?.flatten();
    let id = match existing {
        Some(id) => id,
        None => create()?,
    };
    let shown = run(&["show", &id, "--json"]).ok().and_then(|output| tunnel_of(&output));
    if !shown.is_some_and(|tunnel| has_port(&tunnel, port)) {
        run(&["port", "create", &id, "--port-number", &port.to_string(), "--json"])?;
    }
    Ok(id)
}

pub struct Wanted<'a> {
    pub tunnel_id: Option<&'a str>,
    pub port: u16,
}

/// 開始轉發：等 devtunnel 印出「Ready to accept connections」才回傳。回傳的程序要一直留著，結束它就斷線
pub fn host(tunnel_id: &str) -> Result<Child, String> {
    let binary = devtunnels::find_binary().ok_or("沒有 devtunnel")?;
    let mut command = Command::new(binary);
    command.args(["host", tunnel_id]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = devtunnels::quiet(&mut command).spawn().map_err(|e| format!("無法啟動 devtunnel：{e}"))?;
    let (sender, receiver) = mpsc::channel::<Result<(), String>>();
    // stdout、stderr 要一直讀掉，不然緩衝區滿了 devtunnel 會卡住
    let streams: [Box<dyn std::io::Read + Send>; 2] = [
        Box::new(child.stdout.take().ok_or("讀不到 devtunnel 的輸出")?),
        Box::new(child.stderr.take().ok_or("讀不到 devtunnel 的輸出")?),
    ];
    streams.into_iter().for_each(|stream| {
        let sender = sender.clone();
        std::thread::spawn(move || {
            let mut last_line = String::new();
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                if line.contains(READY_MARKER) {
                    let _ = sender.send(Ok(()));
                } else if !line.trim().is_empty() {
                    last_line = line;
                }
            }
            let _ = sender.send(Err(last_line));
        });
    });
    drop(sender);
    let failure = match receiver.recv_timeout(READY_TIMEOUT) {
        Ok(Ok(())) => return Ok(child),
        Ok(Err(last_line)) if !last_line.is_empty() => format!("devtunnel 沒有接上：{last_line}"),
        Ok(Err(_)) => "devtunnel 還沒接上就結束了".to_string(),
        Err(_) => "等不到 devtunnel 接上".to_string(),
    };
    let _ = child.kill();
    let _ = child.wait();
    Err(failure)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tunnel_and_ports() {
        let shown = r#"{ "tunnel": { "tunnelId": "fun-ocean-lkcwwz7.jpe1", "ports": [ { "portNumber": 38211, "protocol": "auto" } ] } }"#;
        let tunnel = tunnel_of(shown).unwrap();
        assert_eq!(tunnel["tunnelId"], "fun-ocean-lkcwwz7.jpe1");
        assert!(has_port(&tunnel, 38211));
        assert!(!has_port(&tunnel, 80));
        // 剛建好還沒有 ports 欄位
        assert!(!has_port(&tunnel_of(r#"{ "tunnel": { "tunnelId": "a.jpe1" } }"#).unwrap(), 38211));
        assert!(tunnel_of("Tunnel not found").is_none());
    }
}
