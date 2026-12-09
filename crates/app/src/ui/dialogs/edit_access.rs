// 2.5, 2.5p: Edit access.

//! Edit access (spec: 2.5): the databases a user can use, with the GRANT and REVOKE
//! statements that Save changes runs; on MongoDB the `updateUser` call that sets the user's
//! roles (design updates AI.4); on PostgreSQL every statement `psql` runs, `\connect` lines
//! included (design updates BN).

use eframe::egui::{self, Margin, Rect, Ui};
use pendevo_core::api::{Command, CoreHandle, Snapshot};
use pendevo_core::databases::admin::{self, Access};
use pendevo_core::databases::instance::Engine;
use pendevo_core::databases::{mongodb, postgres};

use crate::app::{Dialog, UiState};
use crate::ui::dialogs::db_form::Ticks;
use crate::ui::dialogs::{self, Part, db_form};
use crate::ui::pen::{self, PenButton};
use crate::ui::theme::theme;

/// Width of the dialog.
const WIDTH: f32 = 600.0;

/// The Edit access form.
#[derive(Debug, Clone)]
pub struct Form {
    pub instance: String,
    pub user: String,
    pub ticks: Ticks,
    /// The access the ticks started from; when the real access moves away from it (changed
    /// elsewhere), the ticks take the new access except where the user changed them
    /// (roadmap 42.4).
    pub base: Access,
}

/// Brings the ticks up to a real access that changed elsewhere while the dialog was open: a
/// tick the user changed keeps the user's choice, every other tick follows the new access.
///
/// * `ticks` - the ticks in the dialog.
/// * `base` - the access the ticks started from.
/// * `real` - the access as it is now.
///
/// Returns the merged ticks.
fn follow_real_access(ticks: &Ticks, base: &Access, real: &Access) -> Ticks {
    let base_ticks = Ticks::of(base);
    let real_ticks = Ticks::of(real);
    let all = if ticks.all != base_ticks.all {
        ticks.all
    } else {
        real_ticks.all
    };
    let mut names: Vec<String> = Vec::new();
    for name in base_ticks
        .databases
        .iter()
        .chain(&real_ticks.databases)
        .chain(&ticks.databases)
    {
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    let databases = names
        .into_iter()
        .filter(|name| {
            let ticked = ticks.databases.contains(name);
            if ticked != base_ticks.databases.contains(name) {
                ticked
            } else {
                real_ticks.databases.contains(name)
            }
        })
        .collect();
    Ticks { all, databases }
}

/// Draws Edit access.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state with the form.
/// * `snapshot` - the instances.
/// * `core` - for sending the command.
/// * `instance` - the instance.
/// * `user` - the user.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    instance: &str,
    user: &str,
) {
    let found = db_form::instance(snapshot, instance).and_then(|view| {
        view.instance
            .users
            .iter()
            .find(|existing| existing.name == user)
            .map(|existing| (view, existing.access.clone()))
    });
    let Some((view, before)) = found else {
        dialogs::close(state);
        return;
    };
    let mut form = match state.dialogs.edit_access.take() {
        Some(form) if form.instance == instance && form.user == user => form,
        _ => Form {
            instance: instance.to_owned(),
            user: user.to_owned(),
            ticks: Ticks::of(&before),
            base: before.clone(),
        },
    };
    if form.base != before {
        form.ticks = follow_real_access(&form.ticks, &form.base, &before);
        form.base = before.clone();
    }
    let after = form.ticks.access();
    let engine = view.instance.engine;
    let databases: Vec<String> = view
        .databases
        .iter()
        .map(|database| database.name.clone())
        .collect();
    let statements = save_statements(engine, user, &before, &after, &databases);
    let hosts = sign_in_line(engine);
    let mut save = false;
    let mut cancel = false;
    let mut reset = false;
    let title = format!("Edit access · {user}");
    let closed = dialogs::frame(
        ctx,
        page,
        "edit-access",
        &title,
        WIDTH,
        &mut form,
        |ui, form| {
            let theme = theme();
            egui::Frame::new()
                .fill(theme.paper)
                .corner_radius(8)
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    pen::text_and_buttons(
                        ui,
                        |ui| {
                            if ui.add(PenButton::new("Reset password")).clicked() {
                                reset = true;
                            }
                        },
                        |ui| {
                            ui.vertical(|ui| {
                                let on = format!(
                                    " on {}",
                                    db_form::instance_choice(view, &snapshot.components)
                                );
                                dialogs::paragraph(
                                    ui,
                                    &[(user, Part::Bold), (on.as_str(), Part::Plain)],
                                    13.0,
                                    theme.ink,
                                    theme.ink,
                                );
                                pen::text(ui, hosts, theme.body(12.0), theme.muted);
                            });
                        },
                    );
                });
            ui.add_space(14.0);
            dialogs::label(ui, "Databases this user can use");
            db_form::checklist(ui, &view.databases, &mut form.ticks, Some(&before));
            ui.add_space(14.0);
            db_form::privileges(ui, engine);
            ui.add_space(14.0);
            on_save(ui, &statements);
        },
        |ui, _| {
            let button = PenButton::primary("Save changes").enabled(!statements.is_empty());
            if ui.add(button).clicked() {
                save = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
        },
    );
    if save {
        core.send(Command::ChangeAccess {
            instance: instance.to_owned(),
            user: user.to_owned(),
            access: after,
            based_on: Some(before),
        });
        dialogs::close(state);
        return;
    }
    if reset {
        dialogs::close(state);
        state.dialog = Some(Dialog::ResetPassword(instance.to_owned(), user.to_owned()));
        return;
    }
    if closed || cancel {
        dialogs::close(state);
        return;
    }
    state.dialogs.edit_access = Some(form);
}

/// Returns the statements Save changes runs, built the same way the core builds them when it
/// changes the access.
///
/// * `engine` - the instance's engine.
/// * `user` - the user.
/// * `before` - the user's current access.
/// * `after` - the ticked access.
/// * `databases` - every database of the instance, in the order the core knows them.
///
/// Returns the statements; empty when nothing changes.
fn save_statements(
    engine: Engine,
    user: &str,
    before: &Access,
    after: &Access,
    databases: &[String],
) -> Vec<String> {
    match engine {
        Engine::Postgresql => {
            postgres::change_access(user, before, after, databases).unwrap_or_default()
        }
        Engine::Mongodb if after == before => Vec::new(),
        Engine::Mongodb => mongodb::change_access_script(user, after)
            .map(|script| vec![script.trim_end().to_owned()])
            .unwrap_or_default(),
        _ => admin::change_access(user, before, after).unwrap_or_default(),
    }
}

/// Returns the grey line under the user's name: where the user signs in.
///
/// * `engine` - the instance's engine.
fn sign_in_line(engine: Engine) -> &'static str {
    match engine {
        Engine::Mongodb => "Signs in to admin · password stored encrypted",
        Engine::Postgresql => "Role that can sign in · password stored encrypted",
        _ => "Hosts 127.0.0.1 and localhost · password stored encrypted",
    }
}

/// Draws the "On save" box with the statements Save changes runs, and the note about open
/// connections.
///
/// * `ui` - the dialog body.
/// * `statements` - the GRANT and REVOKE statements.
fn on_save(ui: &mut Ui, statements: &[String]) {
    let theme = theme();
    pen::warn_box(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        pen::text(ui, "On save", theme.bold(12.0), theme.warn_text);
        ui.add_space(4.0);
        if statements.is_empty() {
            pen::text(
                ui,
                "Nothing changes yet.",
                theme.body(12.0),
                theme.warn_text,
            );
        }
        for statement in statements {
            pen::wrapped(ui, statement.as_str(), theme.mono(12.0), theme.warn_text);
        }
    });
    ui.add_space(8.0);
    pen::text(
        ui,
        "Connections already open keep their old rights until they reconnect.",
        theme.body(12.0),
        theme.muted,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn postgresql_shows_every_statement_psql_runs() {
        let databases = names(&["reports", "shop", "analytics", "old_test"]);
        let before = Access::Databases(names(&["shop", "old_test"]));
        let after = Access::Databases(names(&["shop", "analytics"]));
        let shown = save_statements(Engine::Postgresql, "shop", &before, &after, &databases);
        assert_eq!(
            shown,
            vec![
                "REVOKE ALL ON DATABASE \"old_test\" FROM \"shop\";",
                "\\connect \"old_test\"",
                "REVOKE ALL ON ALL SEQUENCES IN SCHEMA public FROM \"shop\";",
                "REVOKE ALL ON ALL TABLES IN SCHEMA public FROM \"shop\";",
                "REVOKE ALL ON SCHEMA public FROM \"shop\";",
                "GRANT ALL ON DATABASE \"analytics\" TO \"shop\";",
                "\\connect \"analytics\"",
                "GRANT ALL ON SCHEMA public TO \"shop\";",
                "GRANT ALL ON ALL TABLES IN SCHEMA public TO \"shop\";",
                "GRANT ALL ON ALL SEQUENCES IN SCHEMA public TO \"shop\";",
                "\\connect \"postgres\"",
            ]
        );
        assert_eq!(
            shown,
            postgres::change_access("shop", &before, &after, &databases).unwrap_or_default()
        );
    }

    #[test]
    fn mysql_keeps_its_grant_and_revoke() {
        let before = Access::Databases(names(&["shop"]));
        let after = Access::Databases(names(&["shop", "crm"]));
        let shown = save_statements(Engine::Mysql, "shop", &before, &after, &[]);
        assert_eq!(
            shown,
            admin::change_access("shop", &before, &after).unwrap_or_default()
        );
        assert!(!shown.is_empty());
        assert!(shown.iter().all(|statement| !statement.starts_with('\\')));
    }

    #[test]
    fn nothing_changes_when_the_ticks_are_the_same() {
        let access = Access::Databases(names(&["shop"]));
        for engine in [Engine::Mysql, Engine::Postgresql, Engine::Mongodb] {
            assert!(
                save_statements(engine, "shop", &access, &access, &names(&["shop"])).is_empty()
            );
        }
    }

    /// Access changed elsewhere while the dialog was open: the ticks the user did not touch
    /// follow it, so Save never revokes a grant made meanwhile (roadmap 42.4).
    #[test]
    fn ticks_follow_a_change_made_elsewhere_except_where_the_user_changed_them() {
        let base = Access::Databases(names(&["shop"]));
        // The user ticked crm; meanwhile blog was granted elsewhere.
        let ticks = Ticks {
            all: false,
            databases: names(&["shop", "crm"]),
        };
        let real = Access::Databases(names(&["shop", "blog"]));
        let merged = follow_real_access(&ticks, &base, &real);
        assert!(!merged.all);
        assert_eq!(merged.databases, names(&["shop", "blog", "crm"]));
        // The user unticked shop; blog granted elsewhere is kept.
        let ticks = Ticks {
            all: false,
            databases: Vec::new(),
        };
        let merged = follow_real_access(&ticks, &base, &real);
        assert_eq!(merged.databases, names(&["blog"]));
        // All databases granted elsewhere, the user did not touch "all".
        let merged = follow_real_access(&ticks, &base, &Access::All);
        assert!(merged.all);
    }

    #[test]
    fn the_sign_in_line_names_what_the_engine_has() {
        assert!(sign_in_line(Engine::Postgresql).starts_with("Role that can sign in"));
        assert!(sign_in_line(Engine::Mysql).starts_with("Hosts 127.0.0.1"));
        assert!(sign_in_line(Engine::Mongodb).starts_with("Signs in to admin"));
    }
}
