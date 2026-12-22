//! 共用核心：協定型別、agent 狀態與 store、計時器、驗證、登記檔。其他區塊都依賴這裡，這裡不依賴其他區塊
//! （例外：[`world::World`] 與 [`context::ServerContext`] 持有各區塊的狀態型別，只是「放著」，不呼叫它們的邏輯）。
//!
//! 這一層已經完整搬完並有單元測試；各區塊的 worker 不要改這裡的檔案。真的缺東西（例如一個新的訊息欄位）
//! 請在回報裡寫出來，由整合的人統一加，避免多人同時改同一個檔案。

pub mod adapter;
pub mod agent;
pub mod auth;
pub mod constants;
pub mod context;
pub mod frames;
pub mod messages;
pub mod path_key;
pub mod paths;
pub mod provider;
pub mod registry;
pub mod resend;
pub mod schemas;
pub mod store;
pub mod team;
pub mod timers;
pub mod token;
pub mod world;
