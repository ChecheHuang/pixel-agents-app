//! 自動偵測 git repo 的訊息流程（資料見 `persistence::projects`）：改上層資料夾、重新掃描，掃完有變才廣播新清單。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::core::context::ServerContext;
use crate::core::messages::ServerMessage;
use crate::core::store::ClientChannel;
use crate::core::world::WorldStopped;
use crate::persistence::config;
use crate::persistence::projects::{self, RootEdit};

use super::burst::Outgoing;
use super::views;

/// 開畫面時，上次掃描超過這麼久才重掃。
const SCAN_MAX_AGE: Duration = Duration::from_secs(10 * 60);

/// 改上層資料夾：成功就廣播新的上層清單並重掃；被拒絕只回覆發訊者（附原因）。
pub(crate) async fn change_roots(ctx: &Arc<ServerContext>, channel: &ClientChannel, edit: RootEdit) -> Result<(), WorldStopped> {
    let reply_to = channel.clone();
    let is_saved = ctx
        .runtime
        .call(move |world| match projects::edit_project_roots(&world.paths, &edit) {
            Ok(roots) => {
                world.store.broadcast(ServerMessage::ProjectRootsLoaded { roots, error: None });
                true
            }
            Err(error) => {
                let roots = projects::project_roots(&config::read_config(&world.paths));
                Outgoing::Message(ServerMessage::ProjectRootsLoaded { roots, error: Some(error) }).send(&reply_to);
                false
            }
        })
        .await?;
    if is_saved {
        rescan(ctx);
    }
    Ok(())
}

/// 畫面剛連上：告訴它目前的上層資料夾；有設、而且上次掃描太舊才重掃。
pub(crate) async fn greet(ctx: &Arc<ServerContext>, channel: &ClientChannel) -> Result<(), WorldStopped> {
    let reply_to = channel.clone();
    let should_scan = ctx
        .runtime
        .call(move |world| {
            let roots = projects::project_roots(&config::read_config(&world.paths));
            let should_scan = !roots.is_empty() && projects::is_scan_stale(&world.paths, SCAN_MAX_AGE);
            Outgoing::Message(ServerMessage::ProjectRootsLoaded { roots, error: None }).send(&reply_to);
            should_scan
        })
        .await?;
    if should_scan {
        rescan(ctx);
    }
    Ok(())
}

/// 背景重掃，不擋住這條連線後面的訊息。同時只跑一次；掃到一半又被要求就記著，跑完再掃一次（設定可能變了）。
pub(crate) fn rescan(ctx: &Arc<ServerContext>) {
    static IS_RUNNING: AtomicBool = AtomicBool::new(false);
    static IS_WANTED: AtomicBool = AtomicBool::new(false);
    IS_WANTED.store(true, Ordering::SeqCst);
    let ctx = Arc::clone(ctx);
    tokio::spawn(async move {
        while IS_WANTED.load(Ordering::SeqCst) {
            if IS_RUNNING.swap(true, Ordering::SeqCst) {
                return;
            }
            IS_WANTED.store(false, Ordering::SeqCst);
            let paths = Arc::clone(&ctx.paths);
            let scanned = tokio::task::spawn_blocking(move || projects::rescan_projects(&paths)).await;
            IS_RUNNING.store(false, Ordering::SeqCst);
            match scanned {
                Ok(Ok(true)) => {
                    let host = ctx.host_directory.clone();
                    // 只有伺服器關閉途中才會失敗：沒有人要收了。
                    let _ = ctx.runtime.call(move |world| world.store.broadcast(views::directories_loaded(world, &host))).await;
                }
                Ok(Ok(false)) => {}
                Ok(Err(error)) => eprintln!("[Pixel Agents] 存偵測到的專案失敗：{error}"),
                Err(error) => eprintln!("[Pixel Agents] 掃描專案失敗：{error}"),
            }
        }
    });
}
