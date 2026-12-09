// 4.1, 4.1b, 4.1c, 4.1d, 4.1e, 4.1f, 4.1g, 4.1h, 4.1i: Settings in four tabs, with Updates in General.

//! The Settings page (spec: 4.1; design updates V): four tabs under the title (General, New
//! projects, Web and domains, Ports and network), each with its groups. Changes are kept in one
//! draft for all tabs until Save; Reset drops the draft. A tab with unsaved edits shows a dot
//! after its name, red when one of its fields is typed wrong.

mod form;
mod general;
mod layout;
mod network;
mod new_projects;
mod web;

use eframe::egui::{
    self, Align, CornerRadius, Layout, Pos2, Rect, ScrollArea, Sense, Ui, UiBuilder, Vec2,
};
use pendevo_core::api::{CoreHandle, Snapshot};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::setting_changes::settings_changes;
use pendevo_core::settings::Settings;

use crate::app::{Dialog, UiState};
use crate::ui::pen::{self, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::outside_changes::{self, Choice};

pub use form::{FieldError, Form, SettingsState, error_message, tab_mark};
use general::{Links, general_tab};
use network::{SharingGroup, ports_and_network_tab};
use new_projects::new_projects_tab;
use web::web_and_domains_tab;

/// Forms keep at most this width (spec: UI rules 14).
const MAX_WIDTH: f32 = 1000.0;

/// The height of the tab row, from the top of a tab's text box to the line under the row.
const TAB_ROW_HEIGHT: f32 = 33.0;

/// The widest the error message beside Reset gets before it wraps.
const MESSAGE_WIDTH: f32 = 280.0;

/// A tab of the Settings page (design updates V).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    /// Folders, closing, terminal, editor and logs (4.1).
    #[default]
    General,
    /// The default builds and the PHP defaults (4.1b).
    NewProjects,
    /// The Web proxy, the domain suffix and its DNS rule, local HTTPS and Sharing (4.1c).
    WebAndDomains,
    /// The port ranges and the HTTP proxy for downloads (4.1d).
    PortsAndNetwork,
}

impl SettingsTab {
    /// Every tab, in the order of the tab row.
    pub const ALL: [SettingsTab; 4] = [
        SettingsTab::General,
        SettingsTab::NewProjects,
        SettingsTab::WebAndDomains,
        SettingsTab::PortsAndNetwork,
    ];

    /// Returns the tab's name, as the tab row and the error message show it.
    pub fn name(self) -> &'static str {
        match self {
            SettingsTab::General => "General",
            SettingsTab::NewProjects => "New projects",
            SettingsTab::WebAndDomains => "Web and domains",
            SettingsTab::PortsAndNetwork => "Ports and network",
        }
    }
}

/// What the tab row shows after a tab's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabMark {
    /// Nothing: the tab's fields are as saved.
    None,
    /// A blue dot: a field of the tab is changed and not saved yet.
    Changed,
    /// A red dot: a field of the tab is typed wrong, so Save is greyed out.
    Wrong,
}

/// Draws the Settings page.
///
/// * `ui` - the central panel.
/// * `state` - the UI state with the draft and the open tab.
/// * `snapshot` - the saved settings, folders and installed versions.
/// * `core` - for Save and the links.
pub fn show(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    let now = ui.input(|input| input.time);
    let mut form = open_draft(state, snapshot, now);
    let baseline = state
        .settings
        .baseline
        .clone()
        .unwrap_or_else(|| snapshot.settings.clone());
    let full = ui.max_rect();
    let right = (full.left() + 32.0 + MAX_WIDTH).min(full.right() - 32.0);
    let rect = Rect::from_min_max(
        Pos2::new(full.left() + 32.0, full.top() + 24.0),
        Pos2::new(right, full.bottom()),
    );
    let mut page = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    let ui = &mut page;
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let built = form.build(snapshot);
    let errors: &[FieldError] = match &built {
        Ok(_) => &[],
        Err(errors) => errors,
    };
    let saved = Form::from_settings(&baseline, snapshot);
    let marks = SettingsTab::ALL.map(|tab| tab_mark(&form, &saved, errors, tab));
    let changed = match &built {
        Ok(settings) => {
            !settings_changes(&baseline, settings, &snapshot.components).is_empty()
                || marks.iter().any(|mark| *mark != TabMark::None)
        }
        Err(_) => true,
    };
    let message = error_message(errors, state.settings.tab);
    let can_save = changed && built.is_ok();
    let mut clicks = save_bar(
        ui,
        state.save_shortcut,
        can_save,
        changed,
        message.as_deref(),
    );
    ui.add_space(14.0);
    if outside_changes_band(ui, state, snapshot) {
        clicks.reset = true;
    }
    tab_row(ui, &mut state.settings.tab, &marks);
    ui.add_space(14.0);
    tab_body(ui, state, &mut form, snapshot, core, rect.width());
    save_or_keep_draft(state, form, built, clicks, snapshot, core, now);
}

/// Takes the draft out of the UI state, or fills a new one from the real settings, and lets it
/// follow changes made outside the page.
///
/// * `state` - the UI state with the draft.
/// * `snapshot` - the real settings and the folders.
/// * `now` - egui's clock, in seconds.
///
/// Returns the draft; the caller puts it back.
fn open_draft(state: &mut UiState, snapshot: &Snapshot, now: f64) -> Form {
    let mut form = match state.settings.form.take() {
        Some(form) => form,
        None => {
            state.settings.baseline = Some(snapshot.settings.clone());
            state.settings.outside_changes.clear();
            Form::from_settings(&snapshot.settings, snapshot)
        }
    };
    state
        .settings
        .follow_real_settings(&mut form, snapshot, now);
    form
}

/// What the buttons of the save bar asked for.
struct BarClicks {
    /// Save was clicked, or Ctrl+S pressed while Save is enabled.
    save: bool,
    /// Reset was clicked, or Load the new values in the band of outside changes.
    reset: bool,
}

/// Draws the page's header: the title and its line on the left, Save, Reset and the error
/// message on the right.
///
/// * `ui` - the page.
/// * `save_shortcut` - Ctrl+S was pressed this frame.
/// * `can_save` - the draft has changes and no field is typed wrong.
/// * `changed` - the draft differs from the saved settings.
/// * `message` - the error message shown left of Reset.
///
/// Returns what was clicked.
fn save_bar(
    ui: &mut Ui,
    save_shortcut: bool,
    can_save: bool,
    changed: bool,
    message: Option<&str>,
) -> BarClicks {
    let theme = theme();
    let mut clicks = BarClicks {
        save: false,
        reset: false,
    };
    pen::text_and_buttons(
        ui,
        |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let clicked = ui
                .add(PenButton::primary("Save").enabled(can_save))
                .clicked();
            if clicked || (save_shortcut && can_save) {
                clicks.save = true;
            }
            if ui.add(PenButton::new("Reset").enabled(changed)).clicked() {
                clicks.reset = true;
            }
            if let Some(message) = message {
                error_text(ui, message);
            }
        },
        |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                pen::text(ui, "Settings", theme.bold(24.0), theme.ink);
                pen::text(
                    ui,
                    "Apply to the whole app. Project settings live in each project.",
                    theme.body(13.0),
                    theme.muted,
                );
            });
        },
    );
    clicks
}

/// Draws the band of settings changed outside the page (4.1e) while there are any, and acts on
/// Keep my edits.
///
/// * `ui` - the page.
/// * `state` - the UI state with the outside changes.
/// * `snapshot` - the real settings.
///
/// Returns whether Load the new values was clicked; the caller then drops the draft.
fn outside_changes_band(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot) -> bool {
    let mut load = false;
    if !state.settings.outside_changes.is_empty() {
        match outside_changes::show(ui, &state.settings.outside_changes) {
            Some(Choice::KeepMyEdits) => {
                // The draft stays; Save writes it over what changed elsewhere.
                state.settings.outside_changes.clear();
                state.settings.baseline = Some(snapshot.settings.clone());
            }
            Some(Choice::LoadTheNewValues) => {
                state.settings.outside_changes.clear();
                load = true;
            }
            None => {}
        }
        ui.add_space(12.0);
    }
    load
}

/// Draws the open tab in its scroll area, then opens the dialog a link or button of the tab
/// asked for.
///
/// * `ui` - the page.
/// * `state` - the UI state with the open tab, the typed Cloudflare domain and the dialogs.
/// * `form` - the draft.
/// * `snapshot` - the saved settings, folders and installed versions.
/// * `core` - for the tabs' buttons and links.
/// * `width` - the width of the page.
fn tab_body(
    ui: &mut Ui,
    state: &mut UiState,
    form: &mut Form,
    snapshot: &Snapshot,
    core: &CoreHandle,
    width: f32,
) {
    let tab = state.settings.tab;
    let mut orphans_clicked = false;
    let mut update_clicked: Option<String> = None;
    let mut https_dialog: Option<Dialog> = None;
    let reveal_updates = std::mem::take(&mut state.settings.reveal_updates);
    let mut parked_error = std::mem::take(&mut state.settings.parked_error);
    let mut sharing_state = SharingGroup {
        domain: std::mem::take(&mut state.settings.cloudflare_domain),
        install: false,
        disconnect: false,
        cancelling: std::mem::take(&mut state.cancelling),
    };
    ScrollArea::vertical()
        .id_salt(("settings", tab.name()))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 12.0);
            ui.set_width(width);
            match tab {
                SettingsTab::General => {
                    let links = Links {
                        orphans: &mut orphans_clicked,
                        cancelling: &mut sharing_state.cancelling,
                        update: &mut update_clicked,
                        reveal_updates,
                        parked_error: &mut parked_error,
                    };
                    general_tab(ui, form, snapshot, core, links)
                }
                SettingsTab::NewProjects => new_projects_tab(ui, form, snapshot),
                SettingsTab::WebAndDomains => web_and_domains_tab(
                    ui,
                    form,
                    snapshot,
                    core,
                    &mut sharing_state,
                    &mut https_dialog,
                ),
                SettingsTab::PortsAndNetwork => ports_and_network_tab(ui, form),
            }
            ui.add_space(8.0);
        });
    state.settings.cloudflare_domain = sharing_state.domain;
    state.settings.parked_error = parked_error;
    state.cancelling = sharing_state.cancelling;
    if orphans_clicked {
        state.dialog = Some(Dialog::Orphans);
    }
    if let Some(version) = update_clicked {
        state.dialog = Some(Dialog::Update(version));
    }
    if sharing_state.install {
        state.dialog = Some(Dialog::InstallComponent(Some(ComponentKind::Cloudflared)));
    }
    if sharing_state.disconnect {
        state.dialog = Some(Dialog::DisconnectCloudflare);
    }
    if https_dialog.is_some() {
        state.dialog = https_dialog;
    }
}

/// Acts on Save and Reset, or keeps the draft for the next frame.
///
/// * `state` - the UI state the draft goes back to.
/// * `form` - the draft.
/// * `built` - the settings built from the draft, or what is wrong with it.
/// * `clicks` - what the save bar asked for.
/// * `snapshot` - the real settings.
/// * `core` - for Save.
/// * `now` - egui's clock, in seconds.
fn save_or_keep_draft(
    state: &mut UiState,
    form: Form,
    built: Result<Settings, Vec<FieldError>>,
    clicks: BarClicks,
    snapshot: &Snapshot,
    core: &CoreHandle,
    now: f64,
) {
    if clicks.save
        && let Ok(settings) = built
    {
        if settings.proxy.domain_suffix != snapshot.settings.proxy.domain_suffix {
            // The confirmation lists the renamed domains, then saves.
            state.dialog = Some(Dialog::ChangeSuffix(Box::new(settings)));
            state.settings.keep_wordpress_address = false;
            state.settings.form = Some(form);
            return;
        }
        // The engine applies the save a moment later; until then the snapshot still holds the
        // old settings, so the draft starts from what was just saved, not from the snapshot.
        state.settings.save(core, &settings, snapshot, now);
        return;
    }
    if clicks.reset {
        // The draft is filled again from the real settings, which become the new starting copy.
        state.settings.form = None;
        state.settings.outside_changes.clear();
        return;
    }
    state.settings.form = Some(form);
}

/// Draws the error message left of Reset, right-aligned and wrapped at [`MESSAGE_WIDTH`].
///
/// * `ui` - the header's right-to-left button row.
/// * `message` - the message.
fn error_text(ui: &mut Ui, message: &str) {
    let theme = theme();
    let mut job = egui::text::LayoutJob::single_section(
        message.to_owned(),
        egui::TextFormat::simple(theme.body(12.0), theme.error_text),
    );
    job.wrap.max_width = MESSAGE_WIDTH;
    job.halign = Align::RIGHT;
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
    // Right-aligned text is laid out to end at the position it is painted at.
    ui.painter()
        .galley(rect.right_top(), galley, theme.error_text);
}

/// Draws the tab row: each tab's name with its dot, the open tab underlined, and a line under
/// the row (drawn like the log tabs of 3.4).
///
/// * `ui` - the page.
/// * `open` - the open tab; a click changes it.
/// * `marks` - what each tab shows after its name, in the order of [`SettingsTab::ALL`].
fn tab_row(ui: &mut Ui, open: &mut SettingsTab, marks: &[TabMark; 4]) {
    let theme = theme();
    let width = ui.available_width();
    let (row, _) = ui.allocate_exact_size(Vec2::new(width, TAB_ROW_HEIGHT), Sense::hover());
    ui.painter().line_segment(
        [
            Pos2::new(row.left(), row.bottom() - 0.5),
            Pos2::new(row.right(), row.bottom() - 0.5),
        ],
        theme.line_stroke(),
    );
    let padding = 14.0;
    let dot_gap = 6.0;
    let dot_size = 7.0;
    let mut left = row.left();
    for (tab, mark) in SettingsTab::ALL.iter().zip(marks) {
        let picked = *tab == *open;
        let (font, colour) = if picked {
            (theme.bold(13.0), theme.ink)
        } else {
            (theme.body(13.0), theme.muted)
        };
        let galley =
            ui.fonts_mut(|fonts| fonts.layout_no_wrap(tab.name().to_owned(), font, colour));
        let dot_room = if *mark == TabMark::None {
            0.0
        } else {
            dot_gap + dot_size
        };
        let tab_width = padding + galley.size().x + dot_room + padding;
        let tab_rect = Rect::from_min_max(
            Pos2::new(left, row.top()),
            Pos2::new(left + tab_width, row.bottom()),
        );
        let response = ui
            .interact(
                tab_rect,
                ui.scope_id().with(("settings-tab", tab.name())),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let response = response.accessible_name(tab.name());
        if response.clicked() {
            *open = *tab;
        }
        let text_top = row.top() + 7.0;
        let text_colour = if !picked && response.hovered() {
            theme.ink
        } else {
            colour
        };
        let text_size = galley.size();
        ui.painter()
            .galley(Pos2::new(left + padding, text_top), galley, text_colour);
        let dot_colour = match mark {
            TabMark::None => None,
            TabMark::Changed => Some(theme.primary),
            TabMark::Wrong => Some(theme.error_dot),
        };
        if let Some(dot_colour) = dot_colour {
            let center = Pos2::new(
                left + padding + text_size.x + dot_gap + dot_size / 2.0,
                text_top + text_size.y / 2.0,
            );
            ui.painter()
                .circle_filled(center, dot_size / 2.0, dot_colour);
        }
        if picked {
            ui.painter().rect_filled(
                Rect::from_min_max(
                    Pos2::new(tab_rect.left(), row.bottom() - 2.0),
                    Pos2::new(tab_rect.right(), row.bottom()),
                ),
                CornerRadius::ZERO,
                theme.primary,
            );
        }
        left += tab_width + 4.0;
    }
}
