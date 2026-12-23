//! 睡覺與叫醒的流程（判斷條件見 [`crate::terminal::nap`]）：World 上挑出候選 → 在 World 外查程序與對話紀錄 →
//! 回 World 再確認一次條件才收（查的這段時間使用者可能剛好送了話）。

use std::path::PathBuf;
use std::sync::Arc;

use crate::core::context::ServerContext;
use crate::core::messages::{AgentId, ServerMessage};
use crate::core::world::{World, WorldStopped};
use crate::terminal::launcher::{self, WakeAgent};
use crate::terminal::nap::{is_quiet_outside, running_processes, veto, Candidate, NapCheck};
use crate::terminal::sessions::{TerminalSession, TerminalSessions};

pub(crate) struct SleepIdle {
    pub viewing: Vec<AgentId>,
    pub idle_ms: u64,
}

fn may_sleep(world: &World, id: AgentId, session: &TerminalSession, idle_ms: u64) -> bool {
    let agents = world.store.agents();
    let Some(agent) = agents.get(id) else { return false };
    let has_teammates = agents.values().any(|other| other.lead_agent_id == Some(id));
    let check = NapCheck { agent, has_teammates, has_draft: session.has_draft(), used_at: session.used_at(), now: world.scheduler.now_ms(), idle_ms };
    veto(&check).is_none()
}

fn candidates(world: &World, terminals: &TerminalSessions, idle_ms: u64) -> Vec<Candidate> {
    world
        .store
        .agents()
        .iter()
        .filter_map(|(id, agent)| Some(Candidate { id, session: terminals.get(id)?, transcript: PathBuf::from(&agent.jsonl_file) }))
        .filter(|candidate| may_sleep(world, candidate.id, &candidate.session, idle_ms))
        .collect()
}

pub(crate) async fn sleep_idle(ctx: &Arc<ServerContext>, request: SleepIdle) -> Result<(), WorldStopped> {
    let SleepIdle { viewing, idle_ms } = request;
    viewing.into_iter().filter_map(|id| ctx.terminals.get(id)).for_each(|session| session.touch());
    let terminals = Arc::clone(&ctx.terminals);
    let found = ctx.runtime.call(move |world| candidates(world, &terminals, idle_ms)).await?;
    if found.is_empty() {
        return Ok(());
    }
    let quiet = tokio::task::spawn_blocking(move || {
        let Some(processes) = running_processes() else { return Vec::new() };
        found.into_iter().filter(|candidate| is_quiet_outside(&candidate.session, &candidate.transcript, &processes)).collect()
    })
    .await
    .unwrap_or_default();
    let terminals = Arc::clone(&ctx.terminals);
    ctx.runtime
        .call(move |world| {
            quiet.into_iter().filter(|candidate| may_sleep(world, candidate.id, &candidate.session, idle_ms)).for_each(|candidate| {
                if terminals.put_to_sleep(candidate.id) {
                    eprintln!("[Pixel Agents] Terminal: Agent {} - 閒置太久，睡著了", candidate.id);
                    world.store.broadcast(ServerMessage::AgentAsleep { agent_id: candidate.id, asleep: true });
                }
            });
        })
        .await
}

pub(crate) async fn wake(ctx: &Arc<ServerContext>, agent_id: AgentId) -> Result<(), WorldStopped> {
    ctx.terminals.wait_nap_exit(agent_id).await;
    let terminals = Arc::clone(&ctx.terminals);
    ctx.runtime
        .call(move |world| {
            let bypass_permissions = super::execute::bypass_permissions(world);
            launcher::wake_agent(world, WakeAgent { terminals: &terminals, agent_id, bypass_permissions });
        })
        .await
}
