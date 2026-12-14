//! LINE 遙控要記住的東西：
//! - 一般設定（開關、綁定的本人、專案資料夾、固定通道）存在小程式資料夾的 line.json
//! - Channel secret 與 access token 存在系統認證管理員（Windows Credential Manager、Mac Keychain），不寫進檔案

use serde_json::{json, Value};
use std::path::PathBuf;

const CONFIG_FILE: &str = "line.json";
const KEYRING_SERVICE: &str = "pixel-agents-app";
const SECRET_ENTRY: &str = "line-channel-secret";
const TOKEN_ENTRY: &str = "line-channel-access-token";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    pub is_enabled: bool,
    /// 綁定的本人 LINE userId；只接受這個人
    pub owner: Option<String>,
    /// LINE 專用 agent 的工作資料夾
    pub project_path: Option<String>,
    /// 固定的 Dev Tunnels 通道（網址不會變）與它接到的本機連接埠
    pub tunnel_id: Option<String>,
    pub port: Option<u16>,
    /// 開了：LINE 傳來的文字先進收件匣（inbox.rs），等使用者在小黑工作室選好派給誰；關著：直接送進 LINE agent
    pub is_inbox_mode: bool,
}

pub fn config_from(value: &Value) -> Config {
    let text = |key: &str| value.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
    Config {
        is_enabled: value.get("isEnabled").and_then(Value::as_bool).unwrap_or(false),
        owner: text("owner"),
        project_path: text("projectPath"),
        tunnel_id: text("tunnelId"),
        port: value.get("port").and_then(Value::as_u64).and_then(|port| u16::try_from(port).ok()).filter(|port| *port > 0),
        is_inbox_mode: value.get("isInboxMode").and_then(Value::as_bool).unwrap_or(false),
    }
}

pub fn config_to(config: &Config) -> Value {
    json!({
        "isEnabled": config.is_enabled,
        "owner": config.owner,
        "projectPath": config.project_path,
        "tunnelId": config.tunnel_id,
        "port": config.port,
        "isInboxMode": config.is_inbox_mode,
    })
}

fn config_path() -> Option<PathBuf> {
    Some(crate::mcp_bridge::app_dir()?.join(CONFIG_FILE))
}

pub fn read_config() -> Config {
    config_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|value| config_from(&value))
        .unwrap_or_default()
}

pub fn write_config(config: &Config) -> Result<(), String> {
    let path = config_path().ok_or("找不到小程式資料夾")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("建不了小程式資料夾：{e}"))?;
    }
    // 先寫暫存檔再改名，寫到一半當機也不會留下壞掉的設定
    let temp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(&config_to(config)).map_err(|e| e.to_string())?;
    std::fs::write(&temp, text).map_err(|e| format!("存不了 LINE 設定：{e}"))?;
    std::fs::rename(&temp, &path).map_err(|e| format!("存不了 LINE 設定：{e}"))
}

/// 讀出來、改、寫回去
pub fn update_config(change: impl FnOnce(Config) -> Config) -> Result<Config, String> {
    let next = change(read_config());
    write_config(&next)?;
    Ok(next)
}

pub struct Secrets {
    pub channel_secret: String,
    pub access_token: String,
}

fn entry(name: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYRING_SERVICE, name).map_err(|e| format!("打不開系統認證管理員：{e}"))
}

fn read_entry(name: &str) -> Result<Option<String>, String> {
    match entry(name)?.get_password() {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("讀不到系統認證管理員裡的 LINE 金鑰：{e}")),
    }
}

/// 兩把金鑰各自存了沒（引導設定時會先後存）
pub fn secrets_presence() -> (bool, bool) {
    let has = |name| read_entry(name).ok().flatten().is_some();
    (has(SECRET_ENTRY), has(TOKEN_ENTRY))
}

pub fn read_secrets() -> Result<Option<Secrets>, String> {
    let (Some(channel_secret), Some(access_token)) = (read_entry(SECRET_ENTRY)?, read_entry(TOKEN_ENTRY)?) else {
        return Ok(None);
    };
    Ok(Some(Secrets { channel_secret, access_token }))
}

fn write_entry(name: &str, value: &str) -> Result<(), String> {
    entry(name)?.set_password(value).map_err(|e| format!("存不進系統認證管理員：{e}"))
}

pub fn write_secrets(Secrets { channel_secret, access_token }: &Secrets) -> Result<(), String> {
    write_channel_secret(channel_secret)?;
    write_access_token(access_token)
}

/// 引導設定時兩把金鑰在不同頁面，各存各的
pub fn write_channel_secret(value: &str) -> Result<(), String> {
    write_entry(SECRET_ENTRY, value)
}

pub fn write_access_token(value: &str) -> Result<(), String> {
    write_entry(TOKEN_ENTRY, value)
}

pub fn delete_secrets() -> Result<(), String> {
    [SECRET_ENTRY, TOKEN_ENTRY].into_iter().try_for_each(|name| match entry(name)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("刪不掉系統認證管理員裡的 LINE 金鑰：{e}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trips() {
        let config = Config {
            is_enabled: true,
            owner: Some("U1".into()),
            project_path: Some("C:\\work".into()),
            tunnel_id: Some("a-b.jpe1".into()),
            port: Some(38211),
            is_inbox_mode: true,
        };
        assert_eq!(config_from(&config_to(&config)), config);
    }

    #[test]
    fn bad_values_fall_back_to_defaults() {
        let config = config_from(&json!({ "isEnabled": "yes", "owner": "", "port": 70000 }));
        assert_eq!(config, Config::default());
    }
}
