//! `pixel-agents-server` 執行檔的參數：`cli.ts` 的 `parseArgs`，只留工坊與 conformance 用得到的。
//!
//! - `--port`／`-p <n>`：1–65535；沒給＝讓系統挑。格式不對是錯誤（Node 版印訊息後以 1 結束）。
//! - `--dist-root <資料夾>`：前端與內建素材的位置（Node 版是 `cli.js` 所在的 `dist/`，Rust 執行檔沒有這種對應，
//!   所以要明講；沒給時用執行檔旁邊的 `dist/`）。
//! - `--help`。其他參數（`--host`、`--allowed-host`、`--no-terminal`、`--pty-host`…）不搬，跟 Node 一樣不認得的就略過。

use std::path::PathBuf;

use crate::core::constants::{MAX_PORT, MIN_PORT};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliArgs {
    pub port: Option<u16>,
    pub dist_root: Option<PathBuf>,
    pub help: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CliError {
    #[error("Missing value for {flag}: expected an integer between {MIN_PORT} and {MAX_PORT}.")]
    MissingPort { flag: String },
    #[error("Invalid --port \"{raw}\": must be an integer between {MIN_PORT} and {MAX_PORT}.")]
    InvalidPort { raw: String },
    #[error("Missing value for --dist-root: expected a folder.")]
    MissingDistRoot,
}

pub const USAGE: &str = "Usage: pixel-agents-server [options]

Options:
  --port, -p <number>   Port to listen on (default: OS-assigned ephemeral port)
  --dist-root <folder>  Folder holding webview/ and assets/ (default: dist/ next to the executable)
  --help                Show this help message";

fn parse_port(flag: &str, raw: Option<&String>) -> Result<u16, CliError> {
    let raw = raw.ok_or_else(|| CliError::MissingPort { flag: flag.to_owned() })?;
    // Number(raw) 接受 "080"、" 80 " 這類寫法；u16 的解析只接受純數字，差異只在這種不會有人用的寫法。
    raw.trim().parse::<u16>().ok().filter(|port| *port >= MIN_PORT).ok_or_else(|| CliError::InvalidPort { raw: raw.clone() })
}

pub fn parse_args(argv: &[String]) -> Result<CliArgs, CliError> {
    let mut args = CliArgs::default();
    let mut rest = argv.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--port" | "-p" => args.port = Some(parse_port(arg, rest.next())?),
            "--dist-root" => args.dist_root = Some(rest.next().map(PathBuf::from).ok_or(CliError::MissingDistRoot)?),
            "--help" => args.help = true,
            _ => {}
        }
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<CliArgs, CliError> {
        parse_args(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn ports() {
        assert_eq!(parse(&["--port", "3555"]).map(|a| a.port), Ok(Some(3555)));
        assert_eq!(parse(&["-p", "1"]).map(|a| a.port), Ok(Some(1)));
        assert_eq!(parse(&[]).map(|a| a.port), Ok(None));
        assert_eq!(parse(&["--port"]), Err(CliError::MissingPort { flag: "--port".into() }));
        assert_eq!(parse(&["--port", "0"]), Err(CliError::InvalidPort { raw: "0".into() }));
        assert_eq!(parse(&["--port", "65536"]), Err(CliError::InvalidPort { raw: "65536".into() }));
        assert_eq!(parse(&["--port", "abc"]), Err(CliError::InvalidPort { raw: "abc".into() }));
    }

    #[test]
    fn dist_root_and_unknown_flags() {
        let args = parse(&["--host", "0.0.0.0", "--dist-root", "C:/x/dist", "--no-terminal"]).expect("可解析");
        assert_eq!(args.dist_root, Some(PathBuf::from("C:/x/dist")));
        assert_eq!(parse(&["--dist-root"]), Err(CliError::MissingDistRoot));
        assert!(parse(&["--help"]).expect("可解析").help);
    }
}
