//! 內附的執行環境：Node.js 加上已裝好的 pixel-agents，使用者不用自己裝 Node。
//!
//! 內嵌只在發布打包時開（`scripts/build-runtime.py` 產生 runtime.zip，`PA_RUNTIME_ZIP` 指到它，
//! build.rs 會發出 `pa_runtime` cfg）；平常 `cargo build` 沒有內嵌，呼叫端要退回「用系統的 node／npx」。
//! 第一次啟動解壓縮到小程式資料夾的 `runtime/<bundle-id>/`，之後版本沒變就直接用。

use std::path::{Path, PathBuf};

use crate::bundled_archive::{ensure_extracted, Extract};

#[cfg(pa_runtime)]
const RUNTIME_ZIP: Option<&[u8]> = Some(include_bytes!(env!("PA_RUNTIME_ZIP_ABS")));
#[cfg(not(pa_runtime))]
const RUNTIME_ZIP: Option<&[u8]> = None;

const RUNTIMES_DIR: &str = "runtime";
const NODE_FILE: &str = if cfg!(windows) { "node.exe" } else { "node" };

/// 解壓縮好、可以直接用的內附執行環境
pub struct Runtime {
    dir: PathBuf,
}

impl Runtime {
    pub fn node(&self) -> PathBuf {
        self.dir.join(NODE_FILE)
    }

    #[cfg(test)]
    pub fn at(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// pixel-agents 的啟動檔，用內附的 node 執行
    pub fn server_cli(&self) -> PathBuf {
        self.dir
            .join("server")
            .join("node_modules")
            .join("pixel-agents")
            .join("dist")
            .join("cli.js")
    }

    /// 放進 agent 的 PATH：終端機裡的 hook、`node ...am.mjs` 才找得到 node
    pub fn bin_dir(&self) -> &Path {
        &self.dir
    }
}

/// 這個執行檔有沒有內附 runtime（開發版沒有）
pub fn is_bundled() -> bool {
    RUNTIME_ZIP.is_some()
}

/// 準備好內附的 runtime：沒內嵌回 Ok(None)；解壓縮失敗回 Err，呼叫端再退回系統的 node
pub fn prepare(app_dir: &Path) -> Result<Option<Runtime>, String> {
    let Some(bytes) = RUNTIME_ZIP else {
        return Ok(None);
    };
    let root = app_dir.join(RUNTIMES_DIR);
    ensure_extracted(Extract { bytes, root: &root }).map(|dir| Some(Runtime { dir }))
}

#[cfg(test)]
mod tests {
    use super::*;

    // 解壓縮的測試在 bundled_archive.rs
    #[test]
    fn dev_builds_have_no_bundled_runtime() {
        if !is_bundled() {
            let dir = std::env::temp_dir().join(format!("pa-runtime-test-none-{}", std::process::id()));
            assert!(prepare(&dir).unwrap().is_none());
        }
    }
}
