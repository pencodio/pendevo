//! Fixtures of the screens that cover the whole window: toasts, left-over processes, closing
//! and quit.

use pendevo_core::api::{Notice, NoticeAction, NoticeLevel, Snapshot};

/// Toasts of every level for the "toasts" preview.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the clock in milliseconds.
pub(super) fn toasts(snapshot: &mut Snapshot, now: u64) {
    let samples = [
        (
            NoticeLevel::Success,
            "shop-api started on https://shop-api.localhost.",
        ),
        (NoticeLevel::Info, "Diagnostics copied to the clipboard."),
        (
            NoticeLevel::Warning,
            "Terminals that are already open keep the old versions. Open a new terminal to use PHP 8.4.",
        ),
        (
            NoticeLevel::Error,
            "MySQL 8.4 stopped unexpectedly (exit code 1). Check its log, then restart it.",
        ),
    ];
    for (index, (level, text)) in samples.into_iter().enumerate() {
        let crash_action = if level == NoticeLevel::Error {
            Some(NoticeAction::Instance("mysql-8.4".to_owned()))
        } else {
            None
        };
        snapshot.notices.push(Notice {
            id: 10 + index as u64,
            level,
            text: text.to_owned(),
            at_ms: now,
            action: crash_action,
        });
    }
}
