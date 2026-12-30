use std::{env, path::Path};

/// scripts/build-windows.sh 把先編好的 claude-shim.exe、pixel-agents-mcp.exe 放在這個資料夾，
/// 設了它主程式就把兩支內嵌進去（見 src/embedded_helpers.rs）
const EMBED_DIR_ENV: &str = "PA_EMBED_DIR";
const EMBEDDED_FILES: [&str; 2] = ["claude-shim.exe", "pixel-agents-mcp.exe"];

/// scripts/build-server-bundle.py 打好的 server-bundle.zip（server 的前端與 hook 程式）；設了它主程式就內嵌（見 src/backend.rs）。
/// 發布版一定要設（scripts/build-windows.sh、Mac 的 CI、quick-swap.ps1）；沒設的是開發版，改讀 frontend/dist。
/// 用內嵌而不是 Tauri 的 resources：免安裝版是單一 exe，沒有放資源的資料夾
const SERVER_BUNDLE_ZIP_ENV: &str = "PA_SERVER_BUNDLE_ZIP";

fn configure_server_bundle_embedding() {
    println!("cargo:rustc-check-cfg=cfg(pa_server_bundle)");
    println!("cargo:rerun-if-env-changed={SERVER_BUNDLE_ZIP_ENV}");
    let Some(path) = env::var_os(SERVER_BUNDLE_ZIP_ENV) else {
        return;
    };
    let path = std::path::absolute(Path::new(&path)).expect("無法取得 server-bundle.zip 的絕對路徑");
    assert!(path.is_file(), "{SERVER_BUNDLE_ZIP_ENV} 指到的檔案不存在：{}", path.display());
    println!("cargo:rerun-if-changed={}", path.display());
    println!("cargo:rustc-cfg=pa_server_bundle");
    println!("cargo:rustc-env=PA_SERVER_BUNDLE_ZIP_ABS={}", path.display());
}

fn configure_embedding() {
    // 讓 rustc 認得這個 cfg，沒內嵌時不會有 unexpected_cfgs 警告
    println!("cargo:rustc-check-cfg=cfg(pa_embedded)");
    println!("cargo:rerun-if-env-changed={EMBED_DIR_ENV}");
    let Some(dir) = env::var_os(EMBED_DIR_ENV) else {
        return;
    };
    // 內嵌只給 Windows 單檔版；Mac 的 MCP 是由 tauri 打包進 .app
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // include_bytes! 的相對路徑是相對於原始檔，所以轉成絕對路徑再交給 rustc
    let dir = std::path::absolute(Path::new(&dir)).expect("無法取得內嵌資料夾的絕對路徑");
    for file in EMBEDDED_FILES {
        let path = dir.join(file);
        assert!(path.is_file(), "{EMBED_DIR_ENV} 指到的資料夾缺 {file}：{}", path.display());
        println!("cargo:rerun-if-changed={}", path.display());
    }
    println!("cargo:rustc-cfg=pa_embedded");
    println!("cargo:rustc-env=PA_EMBED_DIR_ABS={}", dir.display());
}

fn main() {
    configure_embedding();
    configure_server_bundle_embedding();
    // crates/server 編譯時讀的 PIXEL_AGENTS_VERSION 不在這裡設：cargo:rustc-env 只給根套件，碰不到依賴的 crate，
    // 所以放在 .cargo/config.toml 的 [env]（main.rs 的測試檢查它跟 frontend/package.json 的版本一致）
    // pixel-agents 頁面是遠端網址（本機 server），呼叫 app 指令要先宣告，capabilities/remote-zoom.json 才能授權
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["set_page_zoom", "office_window_aspect", "chrome_status", "chrome_open_setup", "speech_start", "speech_stop", "diagnostics_report", "open_new_window", "dev_quick_swap", "recording_audio_settings", "set_recording_audio_settings", "set_theme", "install_claude_desktop_mcp", "claude_desktop_status", "html_proactive", "pick_html_template", "pick_settings_file", "html_template_applied", "clear_html_template", "set_html_proactive", "coding_style", "set_coding_style", "advisor_mode", "set_advisor_mode", "ide_bridge_enabled", "set_ide_bridge", "ide_selection", "ide_status", "pages_list", "pages_find_projects", "page_read", "save_page_download", "page_open_external", "html_to_image_source", "page_delete", "pages_delete", "page_set_mark", "page_reveal", "copy_image_to_clipboard", "arm_shell_launch", "pick_folder", "existing_directories", "create_project_folder", "create_chat_folder", "character_sheet", "character_head", "character_accept", "character_import",
        "character_export", "chat_list", "chat_move", "chat_delete", "chats_delete", "chat_set_pinned", "browser_navigate", "browser_history", "browser_report", "browser_close", "browser_groups", "browser_tab_new_for", "browser_set_owner", "browser_pick", "browser_selection", "browser_capture", "browser_capture_region", "browser_prefer", "browser_sessions", "download_reveal", "browser_tab_close", "browser_popout", "browser_popin", "browser_window_new_tab", "browser_history_panel", "browser_reopen_closed", "browser_history_list", "browser_history_clear", "browser_history_remove", "browser_history_exclude", "browser_history_include", "skills_list", "skill_open", "skill_reveal", "skill_delete", "weather_locate", "weather_fetch", "weather_live_watch", "weather_live_current", "weather_search", "browser_switch_placement", "browser_toggle", "browser_dock_rect", "browser_dock_focus", "browser_dock_cover", "browser_placement_state", "browser_window_show", "browser_window_state", "browser_pop_send", "browser_pop_owner", "browser_pop_chat", "browser_pop_annotate", "browser_pop_annotating", "browser_describe_point", "browser_record_start", "browser_record_stop", "browser_record_status", "browser_countdown", "claude_live_sessions", "external_focus", "external_hosts", "attention_badge", "attention_show_main", "attention_bubble", "attention_bubble_detail", "attention_open", "attention_close", "delete_conversation", "git_status", "git_repos", "git_diff", "git_log", "git_branches", "git_commit_files", "git_commit_info", "git_blame", "git_rename_branch", "git_commit_diff", "git_diff_fold", "git_commit_diff_fold", "git_watch", "files_list", "files_list_many", "files_read", "files_highlight", "files_mermaid_source", "files_search", "files_watch", "files_delete", "files_reveal", "files_open_folder", "files_sheet", "git_stage", "git_unstage", "git_commit", "git_conflict_view", "git_conflict_resolve", "git_conflict_take", "git_operation_continue", "git_operation_abort", "git_pull", "git_fetch", "git_push", "git_checkout", "git_discard", "git_restore_discarded", "git_open_in_editor", "git_commit_message", "git_generate_message", "security_report_dir", "save_clipboard_image", "clipboard_text", "clipboard_set_text", "shell_open", "shell_write", "shell_resize", "shell_close", "tunnel_status", "tunnel_install", "devtunnel_status", "devtunnel_login_start", "devtunnel_login_wait", "devtunnel_login_cancel", "devtunnel_logout", "tunnel_open", "page_share", "tunnel_close", "page_feedback_list", "page_feedback_remove", "clipboard_has_only_image", "clipboard_image_to_file", "notify_agent", "desktop_confirm_settings", "set_desktop_confirm_settings", "image_preview", "recent_images", "agent_handoff_preview", "agent_message_preview", "agent_handoff_send", "claude_has_ended", "agent_relay", "line_status", "line_save_secrets", "line_clear_secrets", "line_set_enabled", "line_set_project", "line_bind_start", "line_unbind", "line_agent_waiting", "line_guide_prepare", "line_set_inbox_mode", "line_inbox", "line_inbox_remove", "agent_last_reply", "activity_overview", "agent_detail", "worktree_create", "worktree_available", "worktree_setup", "worktree_setup_cancel", "worktree_info", "worktree_merge", "worktree_remove", "worktree_discard", "phone_push_config", "phone_push_save", "phone_push_send", "phone_push_test", "check_update", "update_watch", "open_update_page", "update_install", "update_restart", "node_runtime_status", "node_runtime_install", "lan_status", "lan_start", "lan_stop", "phone_camera_pending", "phone_camera_answer", "phone_camera_ended"])),
    )
    .expect("tauri build 失敗");
}
