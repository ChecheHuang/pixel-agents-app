//! 「開一個普通 shell」要用哪一支程式：Windows 是 Git Bash（沒有才用 PowerShell），Mac／Linux 是使用者的登入 shell。
//! claude-shim（辦公室裡的「終端機」角色）與主程式的終端機面板（shells.rs）共用，所以用 #[path] 引入。

use std::path::PathBuf;

#[cfg(windows)]
fn find_on_path(file: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|dir| dir.join(file)).find(|candidate| candidate.is_file())
}

/// Git for Windows 的 bash：git.exe 在 <Git>/cmd 或 <Git>/bin，bash 在 <Git>/bin/bash.exe。
/// 不用 PATH 上的 bash.exe，那可能是 System32 的 WSL
#[cfg(windows)]
fn find_git_bash() -> Option<PathBuf> {
    let from_git = find_on_path("git.exe").and_then(|git| git.parent()?.parent().map(|root| root.join("bin").join("bash.exe")));
    let installed = ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"].into_iter().filter_map(|var| {
        let base = PathBuf::from(std::env::var_os(var)?);
        Some(if var == "LOCALAPPDATA" { base.join("Programs").join("Git") } else { base.join("Git") }.join("bin").join("bash.exe"))
    });
    from_git.into_iter().chain(installed).find(|candidate| candidate.is_file())
}

/// Git Bash → PowerShell 7 → Windows 內建 PowerShell
#[cfg(windows)]
pub fn find_shell() -> (PathBuf, Vec<&'static str>) {
    if let Some(bash) = find_git_bash() {
        return (bash, vec!["--login", "-i"]);
    }
    let powershell = find_on_path("pwsh.exe").unwrap_or_else(|| PathBuf::from("powershell.exe"));
    (powershell, vec!["-NoLogo"])
}

/// 使用者的登入 shell（$SHELL），沒有設定就用 zsh
#[cfg(not(windows))]
pub fn find_shell() -> (PathBuf, Vec<&'static str>) {
    let shell = std::env::var_os("SHELL").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/bin/zsh"));
    (shell, vec!["-l"])
}
