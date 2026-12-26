pub mod capture;
pub mod dialog;
pub mod dialog_verify;
pub mod digits;
pub mod fake;
pub mod forge;
#[cfg(windows)]
mod gpu;
pub mod input;
pub mod park;
pub mod refresh;
pub mod screen_share;
pub mod shop_signals;
pub mod vision;
pub mod windows;

pub use capture::{CaptureBackend, CaptureMode, WindowCapture, capture_window_with_mode};
pub use dialog::{
    DialogVerification, DialogVerifier, MatchState, find_purchase_confirm_button,
    find_shop_refresh_button,
};
pub use dialog_verify::{
    DialogRegion, DialogVerify, PurchaseDialogVerification, purchase_dialog_region,
};
pub use digits::{DigitReader, DigitReading, InkMode};
pub use input::{ClickMode, WindowActions, activate, client_size};
pub use refresh::{RefreshVerification, RefreshVerifier, find_confirm_button};
pub use screen_share::ScreenShareCapture;
pub use vision::{IconScanner, ScanResult, ScannerDetector};
pub use windows::{
    WindowIdentity, WindowInfo, dpi_awareness, enable_per_monitor_dpi, window_identity,
};
