//! Mac（unix）：從 Finder／Dock 開的 app 不會載入使用者 shell 設定裡的 PATH（Homebrew、nvm、`~/.local/bin` 的 claude 都找不到）。
//! 內建 server 開的終端機直接繼承工坊自己的環境，所以啟動時向 login shell 問一次 PATH，設回工坊自己身上。
//! 以前的 Node 版是整個 server 經 `$SHELL -lc` 啟動，效果一樣；這裡沿用同一個 shell 與 `-l`（不加 `-i`，免得互動式設定印東西或卡住）。

/// shell 的設定檔可能會印東西到 stdout，用記號把真正的 PATH 跟它們分開
const MARKER: &str = "__PIXEL_AGENTS_PATH__=";

/// login shell 的輸出 → PATH（純計算）：取最後一個記號後面到行尾；沒有記號或是空的回 None
pub fn path_from_output(output: &str) -> Option<&str> {
    let start = output.rfind(MARKER)? + MARKER.len();
    let path = output[start..].lines().next().unwrap_or("").trim();
    (!path.is_empty()).then_some(path)
}

/// login shell 的 PATH 在前，工坊原本 PATH 裡它沒有的資料夾接在後面（純計算；unix 的 `:` 分隔）
pub fn merge(login: &str, current: &str) -> String {
    login
        .split(':')
        .chain(current.split(':'))
        .filter(|dir| !dir.is_empty())
        .fold(Vec::new(), |mut dirs: Vec<&str>, dir| {
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
            dirs
        })
        .join(":")
}

/// 問 login shell 的 PATH（會開一個 shell 程序，最多等 TIMEOUT）。問不到回 None，呼叫端沿用原本的 PATH
#[cfg(unix)]
pub fn read() -> Option<String> {
    use std::{
        io::Read,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    // 設定檔很重（nvm、conda）時要幾秒；超過就放棄，不要讓工坊卡在啟動
    const TIMEOUT: Duration = Duration::from_secs(5);
    const POLL: Duration = Duration::from_millis(20);
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let mut child = Command::new(shell)
        .args(["-lc", &format!("printf '\\n{MARKER}%s\\n' \"$PATH\"")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .inspect_err(|e| eprintln!("[path] 開不了 login shell，沿用原本的 PATH：{e}"))
        .ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < TIMEOUT => std::thread::sleep(POLL),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                eprintln!("[path] login shell {} 秒內沒回 PATH，沿用原本的", TIMEOUT.as_secs());
                return None;
            }
        }
    }
    let mut output = String::new();
    child.stdout.take()?.read_to_string(&mut output).ok()?;
    path_from_output(&output).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_is_read_after_the_marker_even_when_the_profile_prints_things() {
        let output = format!("Welcome!\nnvm: using node 20\n{MARKER}/opt/homebrew/bin:/usr/bin\n");
        assert_eq!(path_from_output(&output), Some("/opt/homebrew/bin:/usr/bin"));
        assert_eq!(path_from_output("no marker here"), None);
        assert_eq!(path_from_output(&format!("{MARKER}\n")), None);
    }

    #[test]
    fn login_dirs_come_first_and_nothing_is_lost_or_repeated() {
        assert_eq!(
            merge("/opt/homebrew/bin:/usr/bin:/bin", "/usr/bin:/bin:/usr/sbin:/opt/homebrew/bin"),
            "/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin"
        );
        assert_eq!(merge("/a::/a:/b", ""), "/a:/b");
    }
}
