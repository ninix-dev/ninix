//! Ninix 的核心逻辑，负责 UIGF 导入导出、抽卡分析和离线保底规划。
//!
//! 本库不依赖 GPUI，便于独立测试，也可供其他前端复用。

pub mod analysis;
pub mod beyond;
pub mod rules;
pub mod toolbox;
pub mod uigf;

#[cfg(test)]
mod tests;

pub use analysis::{AccountAnalysis, FiveStarEntry, PoolAnalysis};
pub use rules::{GameId, PoolRule};
pub use toolbox::{PityInput, PityPlan};
pub use uigf::{GachaAccount, MergeStats, PullRecord};
