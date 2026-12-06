// 4.1b: the New projects tab of Settings.

//! The New projects tab of the Settings page (spec: 4.1b): the default builds and the PHP
//! defaults a new project starts with.

use eframe::egui::{self, Ui};
use pendevo_core::api::Snapshot;
use pendevo_core::catalog::ComponentKind;
use pendevo_core::settings::WebServerKind;

use crate::ui::pages::project::form;
use crate::ui::pen;
use crate::ui::theme::theme;

use super::form::Form;
use super::layout::{build_row, field_row, group, rows, setting_row, text_field};

/// Draws New projects (4.1b): group Default builds and group PHP defaults.
///
/// * `ui` - the tab.
/// * `form` - the draft.
/// * `snapshot` - the installed builds.
pub(super) fn new_projects_tab(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot) {
    let defaults = &mut form.settings.defaults;
    group(ui, "Default builds", |ui| {
        rows(ui, |ui| {
            build_row(
                ui,
                "PHP",
                "Default PHP",
                &mut defaults.php,
                snapshot,
                ComponentKind::Php,
            );
            let mut server = if defaults.web_server == WebServerKind::Nginx {
                1
            } else {
                0
            };
            setting_row(ui, "Web server", &[], |ui| {
                let choices = ["Apache".to_owned(), "Nginx".to_owned()];
                form::select(ui, "Default web server", &mut server, &choices, 160.0);
            });
            defaults.web_server = if server == 1 {
                WebServerKind::Nginx
            } else {
                WebServerKind::Apache
            };
            build_row(
                ui,
                "Node.js",
                "Default Node.js",
                &mut defaults.node,
                snapshot,
                ComponentKind::Node,
            );
            build_row(
                ui,
                "Apache version",
                "Default Apache",
                &mut defaults.apache,
                snapshot,
                ComponentKind::Apache,
            );
            build_row(
                ui,
                "Nginx version",
                "Default Nginx",
                &mut defaults.nginx,
                snapshot,
                ComponentKind::Nginx,
            );
            build_row(
                ui,
                "Bun",
                "Default Bun",
                &mut defaults.bun,
                snapshot,
                ComponentKind::Bun,
            );
        });
    });
    group(ui, "PHP defaults (each project can override)", |ui| {
        php_defaults(ui, form);
    });
}

/// Draws the PHP defaults: three columns with the label above each field.
///
/// * `ui` - the group.
/// * `form` - the draft.
fn php_defaults(ui: &mut Ui, form: &mut Form) {
    let theme = theme();
    let (memory, upload, time) = (
        &mut form.memory_limit,
        &mut form.upload_max_filesize,
        &mut form.max_execution_time,
    );
    field_row(
        ui,
        3,
        vec![
            (
                "memory_limit",
                Box::new(|ui: &mut Ui, width: f32| {
                    text_field(ui, "memory_limit", memory, width, true)
                }),
            ),
            (
                "upload_max_filesize",
                Box::new(|ui: &mut Ui, width: f32| {
                    text_field(ui, "upload_max_filesize", upload, width, true)
                }),
            ),
            (
                "max_execution_time",
                Box::new(|ui: &mut Ui, width: f32| {
                    text_field(ui, "max_execution_time", time, width, true)
                }),
            ),
        ],
    );
    ui.add_space(10.0);
    let timezone = &mut form.date_timezone;
    let display_errors = &mut form.settings.php.display_errors;
    field_row(
        ui,
        3,
        vec![
            (
                "date.timezone",
                Box::new(|ui: &mut Ui, width: f32| {
                    text_field(ui, "date.timezone", timezone, width, true)
                }),
            ),
            (
                "",
                Box::new(|ui: &mut Ui, _width: f32| {
                    ui.add_space(24.0);
                    pen::checkbox(
                        ui,
                        display_errors,
                        egui::RichText::new("display_errors")
                            .font(theme.body(13.0))
                            .color(theme.ink),
                        true,
                    );
                }),
            ),
        ],
    );
}
