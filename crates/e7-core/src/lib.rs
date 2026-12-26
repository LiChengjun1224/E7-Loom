pub mod config;
pub mod detection;
pub mod failure_recorder;
pub mod forge;
pub mod item;
pub mod layout;
pub mod ports;
pub mod refresh_evidence;
pub mod runner;
pub mod shop_flow;
pub mod state_machine;
pub mod stats;
pub mod storage;
#[cfg(test)]
mod testing;

pub use config::BotConfig;
pub use detection::{Decision, Detection, Evidence, EvidenceKind};
pub use failure_recorder::FailureRecorder;
pub use item::ItemKind;
pub use layout::{
    Anchor, AspectMode, ContentRect, DesignPoint, FrameGeometry, LayoutAnchor, LearnedAnchors,
    PointPolicy, PointSource, Ratio, ResolvedPoint,
};
pub use ports::{
    ActionOutcome, Actions, Capture, CaptureError, Detector, PageSignals, ScanOutcome,
};
pub use runner::{AutomationRunner, RunnerEvent, StatsDelta};
pub use shop_flow::{PendingPurchase, PendingRefresh, ShopFlow};
pub use stats::RunStats;
