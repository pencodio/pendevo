// No design screen: toasts in the corner of the window, drawn with the Sketchbook tokens.

//! Toasts (spec: UI rules; "Auto-restart only where it is safe"): each new [`Notice`] of the
//! snapshot is shown once, in the lower right corner above the page. Info, success and
//! warning toasts fade after a few seconds; error toasts stay until dismissed. When an error
//! arrives while the window is not in front, its taskbar button flashes. A crash toast has
//! View log and Restart buttons; Restart also closes it. A backup's toast has Show in folder
//! (design updates AJ); the one-time Meilisearch key-on toast has Copy .env (BG.2), and the
//! one-time "renew the CA once" toast has Open Settings (BH.2). Other
//! warning and error toasts have a Copy button that puts the message, the end of the related
//! log and the diagnostics on the clipboard, for a bug report.

use eframe::egui::{self, Align2, Area, Id, Margin, Order, Rect, Sense, Ui, Vec2};
use pendevo_core::api::{
    Command, CoreHandle, Notice, NoticeAction, NoticeLevel, OpenTarget, Snapshot,
};
use pendevo_core::databases::connection::meilisearch_env_lines;

use crate::app::{Dialog, UiState};
use crate::ui::dialogs;
use crate::ui::dialogs::service_log::ServiceLog;
use crate::ui::format::{ago, clock, now_ms};
use crate::ui::pen::{self, ButtonKind, ButtonSize, DotStyle, PenButton};
use crate::ui::theme::theme;

/// Width of one toast.
const TOAST_WIDTH: f32 = 360.0;
/// Toasts shown at once; older ones wait until one closes.
const MAX_VISIBLE: usize = 4;
/// Distance from the window's edges and between toasts.
const GAP: f32 = 12.0;

/// The toasts of the session.
#[derive(Debug, Clone, Default)]
pub struct ToastState {
    /// The highest notice id already taken from a snapshot.
    seen: u64,
    /// The toasts still shown, oldest first.
    open: Vec<OpenToast>,
}

/// A toast on screen.
#[derive(Debug, Clone)]
struct OpenToast {
    notice: Notice,
    /// egui's clock when it appeared or was last hovered, in seconds.
    since: f64,
}

/// What the user clicked on a toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToastClick {
    Nothing,
    Close,
    ViewLog,
    Restart,
    Copy,
}

/// A button click on a toast, for [`act`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastAction {
    ViewLog(NoticeAction),
    /// Restart, or Stop on a left-over toast.
    Restart(NoticeAction),
    /// Copy the report of the toast.
    Copy {
        text: String,
        when: String,
        action: Option<NoticeAction>,
        scaling_percent: Option<u32>,
    },
}

/// Returns how long a toast of a level stays, or `None` when it stays until dismissed.
///
/// * `level` - the notice level.
pub fn lifetime(level: NoticeLevel) -> Option<f64> {
    match level {
        NoticeLevel::Info | NoticeLevel::Success => Some(5.0),
        NoticeLevel::Warning => Some(8.0),
        NoticeLevel::Error => None,
    }
}

impl ToastState {
    /// Takes the notices of a snapshot that were not shown yet.
    ///
    /// * `snapshot` - the core's latest snapshot.
    /// * `now` - egui's clock in seconds.
    ///
    /// Returns whether one of the new notices is an error.
    pub fn take_new(&mut self, snapshot: &Snapshot, now: f64) -> bool {
        let mut new_error = false;
        for notice in &snapshot.notices {
            if notice.id <= self.seen {
                continue;
            }
            self.seen = notice.id;
            if notice.level == NoticeLevel::Error {
                new_error = true;
            }
            self.open.push(OpenToast {
                notice: notice.clone(),
                since: now,
            });
        }
        new_error
    }

    /// Closes the toasts whose time is up.
    ///
    /// * `now` - egui's clock in seconds.
    fn expire(&mut self, now: f64) {
        self.open
            .retain(|toast| match lifetime(toast.notice.level) {
                Some(seconds) => now - toast.since < seconds,
                None => true,
            });
    }

    /// Returns the ids of the toasts on screen, oldest first.
    #[cfg(test)]
    fn visible_ids(&self) -> Vec<u64> {
        let start = self.open.len().saturating_sub(MAX_VISIBLE);
        self.open[start..]
            .iter()
            .map(|toast| toast.notice.id)
            .collect()
    }
}

/// Takes new notices, flashes the taskbar for a new error while the window is in the
/// background, and draws the toasts.
///
/// * `context` - the egui context.
/// * `state` - the toasts of the session.
/// * `snapshot` - the core's latest snapshot.
/// * `page` - the area right of the sidebar; toasts sit in its lower right corner.
///
/// Returns the View log or Restart click of this frame, if any; pass it to [`act`].
pub fn show(
    context: &egui::Context,
    state: &mut ToastState,
    snapshot: &Snapshot,
    page: Rect,
) -> Option<ToastAction> {
    let now = context.input(|input| input.time);
    let new_error = state.take_new(snapshot, now);
    let focused = context.input(|input| input.viewport().focused.unwrap_or(true));
    if new_error && !focused {
        flash_taskbar();
    }
    state.expire(now);
    let start = state.open.len().saturating_sub(MAX_VISIBLE);
    let mut bottom = page.bottom() - GAP;
    let mut dismissed: Option<u64> = None;
    let mut clicked: Option<ToastAction> = None;
    let mut hovered: Vec<u64> = Vec::new();
    let native = context.input(|input| input.viewport().native_pixels_per_point);
    let scaling_percent = native.map(crate::ui::format::percent);
    // The newest toast is lowest; older ones stack above it.
    for toast in state.open[start..].iter().rev() {
        let id = toast.notice.id;
        let response = Area::new(Id::unique(("toast", id)))
            .order(Order::Foreground)
            .pivot(Align2::RIGHT_BOTTOM)
            .fixed_pos(egui::pos2(page.right() - GAP, bottom))
            .show(context, |ui| {
                let click = draw_toast(ui, &toast.notice);
                if click == ToastClick::Close || click == ToastClick::Restart {
                    dismissed = Some(id);
                }
                let action = toast.notice.action.clone();
                clicked = match (click, action) {
                    (ToastClick::ViewLog, Some(NoticeAction::CopyMeilisearchEnv(name))) => {
                        copy_meilisearch_env(ui.ctx(), snapshot, &name);
                        clicked.take()
                    }
                    (ToastClick::ViewLog, Some(action)) => Some(ToastAction::ViewLog(action)),
                    (ToastClick::Restart, Some(action)) => Some(ToastAction::Restart(action)),
                    (ToastClick::Copy, action) => Some(ToastAction::Copy {
                        text: shown_text(&toast.notice),
                        when: format!(
                            "{} ({})",
                            clock(toast.notice.at_ms),
                            ago(toast.notice.at_ms, now_ms())
                        ),
                        action,
                        scaling_percent,
                    }),
                    _ => clicked.take(),
                };
            })
            .response;
        if response.contains_pointer() {
            hovered.push(id);
        }
        bottom = response.rect.top() - GAP / 2.0;
    }
    for toast in &mut state.open {
        if hovered.contains(&toast.notice.id) {
            toast.since = now;
        }
    }
    if let Some(id) = dismissed {
        state.open.retain(|toast| toast.notice.id != id);
    }
    // Fading toasts need a frame when their time is up.
    let next = state
        .open
        .iter()
        .filter_map(|toast| lifetime(toast.notice.level).map(|seconds| toast.since + seconds - now))
        .fold(f64::INFINITY, f64::min);
    if next.is_finite() {
        context.request_repaint_after(std::time::Duration::from_secs_f64(next.max(0.05)));
    }
    clicked
}

/// Carries out a View log, Restart or Copy click on a toast.
///
/// * `clicked` - the click [`show`] returned.
/// * `state` - the UI state, for the page or dialog View log opens.
/// * `core` - where Restart and Copy are sent.
pub fn act(clicked: ToastAction, state: &mut UiState, core: &CoreHandle) {
    match clicked {
        ToastAction::Copy {
            text,
            when,
            action,
            scaling_percent,
        } => core.send(Command::CopyNotice {
            text,
            when,
            action,
            scaling_percent,
        }),
        ToastAction::Restart(action) => {
            let command = match action {
                NoticeAction::Instance(name) => Command::RestartInstance(name),
                NoticeAction::Process { project, process } => {
                    Command::RestartProcess { project, process }
                }
                NoticeAction::Proxy => Command::StartProxy,
                NoticeAction::Mailpit => Command::RestartMailpit,
                NoticeAction::StopLeftover(pid) => Command::StopLeftoverProcess(pid),
                // These toasts have no Restart button.
                NoticeAction::ShowInFolder(_)
                | NoticeAction::CopyMeilisearchEnv(_)
                | NoticeAction::OpenHttpsSettings
                | NoticeAction::OpenTerminalPath => return,
            };
            core.send(command);
        }
        // A service log opens over the open dialog, which comes back when the log closes.
        ToastAction::ViewLog(action) => match action {
            NoticeAction::Instance(name) => {
                let log = Dialog::ServiceLog(ServiceLog::Instance(name));
                dialogs::open_over(state, log);
            }
            NoticeAction::Process { project, process } => state.view_log(&project, &process),
            NoticeAction::Proxy => {
                dialogs::open_over(state, Dialog::ServiceLog(ServiceLog::Proxy));
            }
            NoticeAction::Mailpit => {
                dialogs::open_over(state, Dialog::ServiceLog(ServiceLog::Mailpit));
            }
            // This toast has no View log button.
            NoticeAction::StopLeftover(_) => {}
            // Show in folder takes the place of View log: the click carries it out.
            NoticeAction::ShowInFolder(path) => {
                core.send(Command::Open(OpenTarget::ShowInFolder(path)));
            }
            // Copy .env was carried out where the toast is drawn, which has the snapshot.
            NoticeAction::CopyMeilisearchEnv(_) => {}
            // Open Settings takes the place of View log: Settings › Web and domains.
            NoticeAction::OpenHttpsSettings => {
                state.navigate(crate::app::Page::Settings);
                state.settings.tab = crate::ui::pages::settings::SettingsTab::WebAndDomains;
            }
            // Open Terminal PATH takes the place of View log (design updates BI.2).
            NoticeAction::OpenTerminalPath => state.navigate(crate::app::Page::TerminalPath),
        },
    }
}

/// Copies the `.env` lines of a Meilisearch instance, with its key, as the strip's Copy .env
/// does; for the Copy .env button of the key-on toast (design updates BG.2).
///
/// * `context` - the egui context, for the clipboard.
/// * `snapshot` - the instances.
/// * `name` - the instance.
fn copy_meilisearch_env(context: &egui::Context, snapshot: &Snapshot, name: &str) {
    let instance = snapshot
        .instances
        .iter()
        .find(|view| view.instance.name == name);
    if let Some(view) = instance {
        context.copy_text(meilisearch_env_lines(&view.instance, true));
    }
}

/// Returns a toast's message as it is shown, with `{ago}` filled in.
///
/// * `notice` - the toast's notice.
fn shown_text(notice: &Notice) -> String {
    notice.text.replace("{ago}", &ago(notice.at_ms, now_ms()))
}

/// Draws one toast: a dot in the level's colour, the text and a close button, and for a
/// crash the View log and Restart buttons under the text.
///
/// * `ui` - the toast's area.
/// * `notice` - what it says.
///
/// Returns what was clicked.
fn draw_toast(ui: &mut Ui, notice: &Notice) -> ToastClick {
    let theme = theme();
    let (dot, fill) = match notice.level {
        NoticeLevel::Info => (theme.disabled, theme.surface),
        NoticeLevel::Success => (theme.ok, theme.surface),
        NoticeLevel::Warning => (theme.warn, theme.surface),
        NoticeLevel::Error => (theme.error_dot, theme.error_row),
    };
    let text = shown_text(notice);
    // The key-on and renew-once notices are no problem to report: they have Copy .env
    // (design 2.1cu) and Open Settings instead.
    let copyable = matches!(notice.level, NoticeLevel::Warning | NoticeLevel::Error)
        && !matches!(
            notice.action,
            Some(
                NoticeAction::CopyMeilisearchEnv(_)
                    | NoticeAction::OpenHttpsSettings
                    | NoticeAction::OpenTerminalPath
            )
        );
    let mut click = ToastClick::Nothing;
    pen::popup_frame(Margin::symmetric(14, 11))
        .fill(fill)
        .show(ui, |ui| {
            ui.set_width(TOAST_WIDTH - 28.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::new(8.0, 18.0), Sense::hover());
                pen::paint_dot(ui.painter(), dot_rect.center(), 8.0, dot, DotStyle::Filled);
                let close_width = 18.0;
                let copy_width = if copyable { 18.0 + 6.0 } else { 0.0 };
                let text_width = ui.available_width() - close_width - copy_width - 10.0;
                let text_size = Vec2::new(text_width, 0.0);
                let column = egui::Layout::top_down(egui::Align::Min);
                ui.allocate_ui_with_layout(text_size, column, |ui| {
                    ui.set_width(text_width);
                    pen::wrapped(ui, text.as_str(), theme.body(13.0), theme.ink);
                    if let Some(action) = &notice.action {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if let NoticeAction::StopLeftover(_) = action {
                                // Stop takes the place of Restart: the click carries it out.
                                let stop = PenButton::new("Stop")
                                    .size(ButtonSize::Small)
                                    .kind(ButtonKind::DangerOutline);
                                if ui.add(stop).clicked() {
                                    click = ToastClick::Restart;
                                }
                                return;
                            }
                            if let NoticeAction::CopyMeilisearchEnv(_) = action {
                                // The key-on notice: Copy .env takes the place of View log.
                                let copy = PenButton::new("Copy .env").size(ButtonSize::Small);
                                if ui.add(copy).clicked() {
                                    click = ToastClick::ViewLog;
                                }
                                return;
                            }
                            if let NoticeAction::OpenHttpsSettings = action {
                                // The renew-once notice: Open Settings takes the place of
                                // View log.
                                let open = PenButton::new("Open Settings").size(ButtonSize::Small);
                                if ui.add(open).clicked() {
                                    click = ToastClick::ViewLog;
                                }
                                return;
                            }
                            if let NoticeAction::ShowInFolder(_) = action {
                                // A new backup: Show in folder takes the place of View log.
                                let show = PenButton::new("Show in folder").size(ButtonSize::Small);
                                if ui.add(show).clicked() {
                                    click = ToastClick::ViewLog;
                                }
                                return;
                            }
                            let view_log = PenButton::new("View log").size(ButtonSize::Small);
                            if ui.add(view_log).clicked() {
                                click = ToastClick::ViewLog;
                            }
                            let restart = PenButton::new("Restart").size(ButtonSize::Small);
                            if ui.add(restart).clicked() {
                                click = ToastClick::Restart;
                            }
                        });
                    }
                });
                if copyable {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let copy = ui.add(
                        egui::Button::new(
                            egui::RichText::new(egui_phosphor::regular::COPY)
                                .font(theme.body(13.0))
                                .color(theme.muted),
                        )
                        .frame(false)
                        .min_size(Vec2::new(18.0, 18.0)),
                    );
                    if copy
                        .on_hover_text("Copy the message, its log and diagnostics for a bug report")
                        .clicked()
                    {
                        click = ToastClick::Copy;
                    }
                }
                let close = ui.add(
                    egui::Button::new(
                        egui::RichText::new(egui_phosphor::regular::X)
                            .font(theme.body(13.0))
                            .color(theme.muted),
                    )
                    .frame(false)
                    .min_size(Vec2::new(close_width, 18.0)),
                );
                if close.on_hover_text("Dismiss").clicked() {
                    click = ToastClick::Close;
                }
            });
        });
    click
}

/// Flashes PenDevo's taskbar button until the window comes to the front.
fn flash_taskbar() {
    #[cfg(windows)]
    pendevo_core::platform::windows::flash_window(std::process::id());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(id: u64, level: NoticeLevel) -> Notice {
        Notice {
            id,
            level,
            text: format!("notice {id}"),
            at_ms: 0,
            action: None,
        }
    }

    #[test]
    fn each_notice_is_shown_once_and_only_errors_stay() {
        let mut state = ToastState::default();
        let mut snapshot = Snapshot {
            notices: vec![notice(1, NoticeLevel::Info), notice(2, NoticeLevel::Error)],
            ..Snapshot::default()
        };
        assert!(state.take_new(&snapshot, 0.0));
        assert!(!state.take_new(&snapshot, 1.0));
        assert_eq!(state.visible_ids(), vec![1, 2]);
        state.expire(6.0);
        assert_eq!(state.visible_ids(), vec![2]);
        snapshot.notices.push(notice(3, NoticeLevel::Warning));
        assert!(!state.take_new(&snapshot, 6.0));
        state.expire(13.0);
        assert_eq!(state.visible_ids(), vec![2, 3]);
        state.expire(14.5);
        assert_eq!(state.visible_ids(), vec![2]);
    }

    #[test]
    fn at_most_four_toasts_are_visible() {
        let mut state = ToastState::default();
        let mut snapshot = Snapshot::default();
        for id in 1..=6 {
            snapshot.notices.push(notice(id, NoticeLevel::Error));
        }
        state.take_new(&snapshot, 0.0);
        assert_eq!(state.visible_ids(), vec![3, 4, 5, 6]);
    }
}
