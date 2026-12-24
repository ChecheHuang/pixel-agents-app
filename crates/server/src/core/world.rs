//! 執行模型：所有 agent 狀態住在一個「World」裡，由一條專屬執行緒依序處理工作。
//!
//! 為什麼這樣做：Node 是單執行緒事件迴圈，fileWatcher、hookEventHandler、計時器、client 訊息都直接改同一批
//! AgentState 物件，彼此交錯呼叫。照搬成 Rust 若改用多把鎖，鎖的順序會變成新的 bug 來源；改成一條執行緒依序
//! 處理「對 World 做一件事」的工作（[`Job`]），就跟 Node 的語意一樣——同一時間只有一件事在改狀態，順序就是
//! 送進來的順序。
//!
//! - 各區塊的邏輯寫成 `fn xxx(world: &mut World, ...)`，在 World 執行緒上同步執行。這條執行緒不是 tokio 的
//!   worker，所以在裡面做小量的同步檔案 I/O（讀對話紀錄新增的幾行、寫 state 檔）是可以的，跟 Node 的 fs.readSync 一樣；
//!   大量掃描（整個 ~/.claude/projects）請先在 `spawn_blocking` 算好，再把結果用 `exec` 送回來套用。
//! - 從外面（HTTP 處理、WebSocket、PTY 讀取執行緒、notify 回呼）要碰狀態：`handle.exec(|w| ...)`（不等結果）或
//!   `handle.call(|w| ...).await`（等結果）。
//! - 計時器（TS 的 setTimeout／setInterval）：[`Scheduler`]。到時間時把工作送回 World 執行緒；已取消的計時器即使
//!   已經排進佇列也不會執行（Node 的 clearTimeout 之後回呼一定不會跑，這裡要做到同樣的保證）。
//! - 閒置成本：執行緒在 channel 上阻塞等工作，沒事時不吃 CPU。不要在 World 裡加輪詢；能用事件（notify）就用事件。
//!
//! 測試：[`World::for_test`] 用手動時鐘（[`World::advance_time`]），計時器可以決定性地觸發，不必真的等。

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;

use super::adapter::StateAdapter;
use super::paths::AppPaths;
use super::provider::HookProvider;
use super::store::AgentStateStore;
use super::timers::AgentTimers;

/// 對 World 做的一件事。
pub type Job = Box<dyn FnOnce(&mut World) + Send + 'static>;

/// 週期性工作（setInterval 的回呼）：每次觸發都呼叫同一個函式，所以是 `Fn`。
pub type RepeatingJob = Arc<dyn Fn(&mut World) + Send + Sync + 'static>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("World 執行緒已經結束（server 正在關閉）")]
pub struct WorldStopped;

/// 把工作送進 World 執行緒的把手。可以任意複製、跨執行緒傳。
#[derive(Clone)]
pub struct RuntimeHandle {
    tx: mpsc::UnboundedSender<Job>,
}

impl std::fmt::Debug for RuntimeHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuntimeHandle").field("closed", &self.tx.is_closed()).finish()
    }
}

impl RuntimeHandle {
    fn new() -> (Self, mpsc::UnboundedReceiver<Job>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self { tx }, rx)
    }

    /// 排一件工作，不等它做完。
    pub fn exec(&self, job: impl FnOnce(&mut World) + Send + 'static) -> Result<(), WorldStopped> {
        self.tx.send(Box::new(job)).map_err(|_| WorldStopped)
    }

    /// 排一件工作並等它的結果。
    pub async fn call<R: Send + 'static>(
        &self,
        job: impl FnOnce(&mut World) -> R + Send + 'static,
    ) -> Result<R, WorldStopped> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.exec(move |world| {
            // 等結果的一方可能已經放棄（連線斷了）；那就只是沒人收，不是錯誤。
            let _ = reply_tx.send(job(world));
        })?;
        reply_rx.await.map_err(|_| WorldStopped)
    }
}

/// 建立 World 需要的外部依賴。
pub struct WorldDeps {
    pub provider: Arc<dyn HookProvider>,
    pub paths: Arc<AppPaths>,
    pub adapter: Option<Arc<dyn StateAdapter>>,
}

/// 所有 agent 狀態。欄位公開，讓各區塊的函式可以同時借用不同欄位（例如一邊改 store、一邊排計時器）。
pub struct World {
    pub store: AgentStateStore,
    /// 主 store 的等待／允許計時器（timerManager.ts 的 waitingTimers、permissionTimers）。
    pub timers: AgentTimers,
    pub scheduler: Scheduler,
    pub provider: Arc<dyn HookProvider>,
    pub paths: Arc<AppPaths>,
    /// transcript 區塊（對話紀錄監看、agent 生命週期）的狀態。
    pub transcript: crate::transcript::TranscriptState,
    /// hooks 區塊（hook 事件路由）的狀態。
    pub hooks: crate::hooks::HookState,
    /// persistence 區塊（設定、角色、對話清單等檔案的快取）的狀態。
    pub persistence: crate::persistence::PersistenceState,
    handle: RuntimeHandle,
    /// 只有測試用的 World 才有：送進來的工作留在這裡，由 `run_queued_jobs` 手動執行。
    test_inbox: Option<mpsc::UnboundedReceiver<Job>>,
}

impl World {
    fn new(deps: WorldDeps, scheduler: Scheduler, handle: RuntimeHandle) -> Self {
        let mut store = AgentStateStore::new();
        if let Some(adapter) = deps.adapter {
            store.set_adapter(adapter);
        }
        Self {
            store,
            timers: AgentTimers::default(),
            scheduler,
            provider: deps.provider,
            paths: deps.paths,
            transcript: crate::transcript::TranscriptState::new(),
            hooks: crate::hooks::HookState::new(),
            persistence: crate::persistence::PersistenceState::new(),
            handle,
            test_inbox: None,
        }
    }

    /// 自己的把手：給 notify 回呼、PTY 執行緒之類「之後要再回來改狀態」的東西。
    pub fn handle(&self) -> RuntimeHandle {
        self.handle.clone()
    }

    /// 測試用的 World：手動時鐘、不開執行緒。
    pub fn for_test(deps: WorldDeps) -> Self {
        let (handle, inbox) = RuntimeHandle::new();
        let mut world = Self::new(deps, Scheduler::manual(), handle);
        world.test_inbox = Some(inbox);
        world
    }

    /// 測試用：執行所有已經 `exec` 進來的工作（包括執行中又排進來的）。
    pub fn run_queued_jobs(&mut self) {
        while let Some(job) = self.test_inbox.as_mut().and_then(|inbox| inbox.try_recv().ok()) {
            job(self);
        }
    }

    /// 測試用：已經排進來、還沒執行的工作數。
    #[cfg(test)]
    pub fn queued_jobs(&self) -> usize {
        self.test_inbox.as_ref().map_or(0, |inbox| inbox.len())
    }

    /// 測試用：手動時鐘往前走 `ms` 毫秒，依時間順序執行到期的計時器（每個計時器之後也執行排進來的工作）。
    /// 只能用在 `for_test` 建的 World。
    pub fn advance_time(&mut self, ms: u64) {
        let target = self.scheduler.now_ms() + ms;
        while let Some(job) = self.scheduler.take_due_manual(target) {
            job(self);
            self.run_queued_jobs();
        }
        self.scheduler.set_manual_now(target);
    }
}

/// World 執行緒。drop 時不會自動停；呼叫 [`WorldThread::stop`]。
pub struct WorldThread {
    handle: RuntimeHandle,
    join: std::thread::JoinHandle<()>,
}

impl WorldThread {
    /// 開 World 執行緒。必須在 tokio runtime 裡呼叫（計時器要用目前的 runtime）。
    pub fn spawn(deps: WorldDeps) -> std::io::Result<Self> {
        let runtime = tokio::runtime::Handle::current();
        let (handle, mut inbox) = RuntimeHandle::new();
        let thread_handle = handle.clone();
        let join = std::thread::Builder::new().name("pixel-agents-world".into()).spawn(move || {
            // World 上的工作要能 tokio::spawn（例如叫醒終端機後等它安靜下來）；只是設定目前的 runtime，不影響下面的 blocking_recv
            let _in_runtime = runtime.enter();
            let scheduler = Scheduler::live(runtime.clone(), thread_handle.clone());
            let mut world = World::new(deps, scheduler, thread_handle);
            // blocking_recv：所有把手都 drop（或 stop 送來的結束工作）時回 None，迴圈結束。
            while let Some(job) = inbox.blocking_recv() {
                job(&mut world);
                if world.scheduler.stop_requested {
                    break;
                }
            }
            world.scheduler.cancel_all();
        })?;
        Ok(Self { handle, join })
    }

    pub fn handle(&self) -> RuntimeHandle {
        self.handle.clone()
    }

    /// 先執行 `last`（例如 runtime.dispose：關掉 watcher、存檔），再結束執行緒並等它收完。
    pub fn stop(self, last: impl FnOnce(&mut World) + Send + 'static) -> Result<(), WorldStopped> {
        self.handle.exec(move |world| {
            last(world);
            world.scheduler.stop_requested = true;
        })?;
        self.join.join().map_err(|_| WorldStopped)
    }
}

// ── 計時器 ──────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimerId(u64);

/// 手動時鐘的起點（任意的固定值，讓測試裡的 now_ms 看起來像真的時間戳）。
const MANUAL_EPOCH_MS: u64 = 1_700_000_000_000;

enum Pending {
    Once(Job),
    Every { period: u64, job: RepeatingJob },
}

enum Backend {
    Live { runtime: tokio::runtime::Handle, handle: RuntimeHandle, tasks: HashMap<TimerId, AbortHandle> },
    Manual { now: u64, queue: BTreeMap<(u64, TimerId), (TimerId, Pending)> },
}

/// setTimeout／setInterval／Date.now 的替代品。
pub struct Scheduler {
    next_id: u64,
    backend: Backend,
    stop_requested: bool,
}

impl Scheduler {
    fn live(runtime: tokio::runtime::Handle, handle: RuntimeHandle) -> Self {
        Self { next_id: 0, backend: Backend::Live { runtime, handle, tasks: HashMap::new() }, stop_requested: false }
    }

    fn manual() -> Self {
        Self { next_id: 0, backend: Backend::Manual { now: MANUAL_EPOCH_MS, queue: BTreeMap::new() }, stop_requested: false }
    }

    fn next_timer_id(&mut self) -> TimerId {
        self.next_id += 1;
        TimerId(self.next_id)
    }

    /// 現在時間（ms since epoch）。TS 的 Date.now() 一律改呼叫這個，測試才能控制時間。
    pub fn now_ms(&self) -> u64 {
        match &self.backend {
            Backend::Live { .. } => SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0),
            Backend::Manual { now, .. } => *now,
        }
    }

    /// setTimeout。
    pub fn after(&mut self, delay_ms: u64, job: impl FnOnce(&mut World) + Send + 'static) -> TimerId {
        let id = self.next_timer_id();
        let job: Job = Box::new(job);
        match &mut self.backend {
            Backend::Live { runtime, handle, tasks } => {
                let handle = handle.clone();
                let task = runtime.spawn(async move {
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    // World 已經結束就沒有要做的事了。
                    let _ = handle.exec(move |world| {
                        if world.scheduler.finish(id) {
                            job(world);
                        }
                    });
                });
                tasks.insert(id, task.abort_handle());
            }
            Backend::Manual { now, queue } => {
                queue.insert((*now + delay_ms, id), (id, Pending::Once(job)));
            }
        }
        id
    }

    /// setInterval：第一次在 `period_ms` 之後（不是立刻）。
    pub fn every(&mut self, period_ms: u64, job: impl Fn(&mut World) + Send + Sync + 'static) -> TimerId {
        let id = self.next_timer_id();
        let job: RepeatingJob = Arc::new(job);
        match &mut self.backend {
            Backend::Live { runtime, handle, tasks } => {
                let handle = handle.clone();
                let task = runtime.spawn(async move {
                    let period = Duration::from_millis(period_ms.max(1));
                    let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
                    // 電腦睡眠醒來時不要一口氣補跑好幾次。
                    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                    loop {
                        ticks.tick().await;
                        let job = Arc::clone(&job);
                        let sent = handle.exec(move |world| {
                            if world.scheduler.is_live(id) {
                                job(world);
                            }
                        });
                        if sent.is_err() {
                            break;
                        }
                    }
                });
                tasks.insert(id, task.abort_handle());
            }
            Backend::Manual { now, queue } => {
                queue.insert((*now + period_ms, id), (id, Pending::Every { period: period_ms, job }));
            }
        }
        id
    }

    /// clearTimeout／clearInterval。已經到期、排在佇列裡還沒執行的也一併作廢。
    pub fn cancel(&mut self, id: TimerId) {
        match &mut self.backend {
            Backend::Live { tasks, .. } => {
                if let Some(task) = tasks.remove(&id) {
                    task.abort();
                }
            }
            Backend::Manual { queue, .. } => queue.retain(|_, (pending_id, _)| *pending_id != id),
        }
    }

    /// tokio 執行環境（World 執行緒不是 tokio 的執行緒，要開非同步工作——例如等終端機結束——就用它）。
    /// 測試用的手動時鐘沒有，回 None。
    pub fn tokio_handle(&self) -> Option<&tokio::runtime::Handle> {
        match &self.backend {
            Backend::Live { runtime, .. } => Some(runtime),
            Backend::Manual { .. } => None,
        }
    }

    pub fn is_live(&self, id: TimerId) -> bool {
        match &self.backend {
            Backend::Live { tasks, .. } => tasks.contains_key(&id),
            Backend::Manual { queue, .. } => queue.values().any(|(pending_id, _)| *pending_id == id),
        }
    }

    /// 一次性計時器到期：還沒被取消就登出並回 true。
    fn finish(&mut self, id: TimerId) -> bool {
        match &mut self.backend {
            Backend::Live { tasks, .. } => tasks.remove(&id).is_some(),
            // 手動時鐘在 take_due_manual 就已經移出佇列。
            Backend::Manual { .. } => true,
        }
    }

    fn cancel_all(&mut self) {
        match &mut self.backend {
            Backend::Live { tasks, .. } => tasks.drain().for_each(|(_, task)| task.abort()),
            Backend::Manual { queue, .. } => queue.clear(),
        }
    }

    fn set_manual_now(&mut self, target: u64) {
        if let Backend::Manual { now, .. } = &mut self.backend {
            *now = target;
        }
    }

    /// 手動時鐘：取出最早一個在 `target` 以前到期的工作，時鐘撥到它的到期時間；週期性的重新排下一次。
    fn take_due_manual(&mut self, target: u64) -> Option<Job> {
        let Backend::Manual { now, queue } = &mut self.backend else { return None };
        let (&(deadline, key_id), _) = queue.first_key_value().filter(|((deadline, _), _)| *deadline <= target)?;
        let (id, pending) = queue.remove(&(deadline, key_id))?;
        *now = deadline;
        match pending {
            Pending::Once(job) => Some(job),
            Pending::Every { period, job } => {
                queue.insert((deadline + period.max(1), id), (id, Pending::Every { period, job: Arc::clone(&job) }));
                Some(Box::new(move |world: &mut World| job(world)))
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use crate::core::provider::test_support::FakeProvider;

    pub fn test_world() -> World {
        World::for_test(WorldDeps {
            provider: Arc::new(FakeProvider::default()),
            paths: Arc::new(AppPaths::new(std::env::temp_dir().join("pixel-agents-server-test-home"))),
            adapter: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::test_world;
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn manual_timers_fire_in_deadline_order() {
        let mut world = test_world();
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        for (delay, label) in [(300, "c"), (100, "a"), (200, "b")] {
            let log = Arc::clone(&log);
            world.scheduler.after(delay, move |_| log.lock().expect("測試鎖").push(label));
        }
        world.advance_time(150);
        assert_eq!(*log.lock().expect("測試鎖"), vec!["a"]);
        world.advance_time(1_000);
        assert_eq!(*log.lock().expect("測試鎖"), vec!["a", "b", "c"]);
    }

    #[test]
    fn cancelled_timers_never_run() {
        let mut world = test_world();
        let fired = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&fired);
        let id = world.scheduler.after(100, move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        assert!(world.scheduler.is_live(id));
        world.scheduler.cancel(id);
        assert!(!world.scheduler.is_live(id));
        world.advance_time(1_000);
        assert_eq!(fired.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn repeating_timers_fire_each_period_until_cancelled() {
        let mut world = test_world();
        let fired = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&fired);
        let id = world.scheduler.every(100, move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        world.advance_time(350);
        assert_eq!(fired.load(Ordering::SeqCst), 3);
        world.scheduler.cancel(id);
        world.advance_time(1_000);
        assert_eq!(fired.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn now_moves_with_the_manual_clock() {
        let mut world = test_world();
        let start = world.scheduler.now_ms();
        world.advance_time(2_500);
        assert_eq!(world.scheduler.now_ms(), start + 2_500);
    }

    #[test]
    fn a_timer_can_schedule_another_within_the_same_advance() {
        let mut world = test_world();
        let fired = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&fired);
        world.scheduler.after(100, move |w| {
            let counter = Arc::clone(&counter);
            w.scheduler.after(100, move |_| {
                counter.fetch_add(1, Ordering::SeqCst);
            });
        });
        world.advance_time(250);
        assert_eq!(fired.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn queued_jobs_run_on_demand_in_order() {
        let mut world = test_world();
        let handle = world.handle();
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        for n in 0..3 {
            let log = Arc::clone(&log);
            handle.exec(move |_| log.lock().expect("測試鎖").push(n)).expect("World 還在");
        }
        world.run_queued_jobs();
        assert_eq!(*log.lock().expect("測試鎖"), vec![0, 1, 2]);
    }

    #[tokio::test]
    async fn live_world_runs_calls_and_cancels_fired_but_queued_timers() {
        let thread = WorldThread::spawn(WorldDeps {
            provider: Arc::new(crate::core::provider::test_support::FakeProvider::default()),
            paths: Arc::new(AppPaths::new(std::env::temp_dir())),
            adapter: None,
        })
        .expect("開得了執行緒");
        let handle = thread.handle();
        assert_eq!(handle.call(|w| w.store.next_agent_id).await, Ok(1));

        let fired = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&fired);
        let id = handle
            .call(move |w| {
                w.scheduler.after(10, move |_| {
                    counter.fetch_add(1, Ordering::SeqCst);
                })
            })
            .await
            .expect("World 還在");
        // 讓計時器到期並把工作排進佇列，再取消：已排隊的工作也不能執行。
        handle
            .call(move |w| {
                std::thread::sleep(Duration::from_millis(50));
                w.scheduler.cancel(id);
            })
            .await
            .expect("World 還在");
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(handle.call(|_| ()).await, Ok(()));
        assert_eq!(fired.load(Ordering::SeqCst), 0);

        let stopped = tokio::task::spawn_blocking(move || thread.stop(|w| w.store.persist())).await;
        assert!(matches!(stopped, Ok(Ok(()))));
        assert_eq!(handle.call(|_| ()).await, Err(WorldStopped));
    }
}
