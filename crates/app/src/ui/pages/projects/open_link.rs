// 1.1v, 1.1w, 1.1x, 1.1y, 1.3r, 1.3s, 1.3t, 1.3u: Start and Restart that open the browser,
// Open while Starting, and the domain as a link.

//! Start on a Stopped project and Restart on a Crashed one also open its address in the
//! browser, where the Web proxy's start page shows the progress (design updates BL 9, 14); a
//! Starting project's row has Open to follow the start (BL 14); the domain next to a project's
//! name opens the address on a click (BL 10). All only while the Web proxy runs. What follows
//! a start opens the start page's own address, so it shows at once (BL 15). Used by the
//! project row and the project page header.

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Ui, text::LayoutJob};
use pendevo_core::api::{
    Command, CoreHandle, OpenTarget, ProcessState, ProjectStatus, ProjectView, Snapshot,
};
use pendevo_core::project::RunIn;

use crate::ui::pages::projects::row::project_url;
use crate::ui::theme::theme;

/// Returns whether the Web proxy runs, so a project's domain answers in the browser.
///
/// * `snapshot` - the core's snapshot.
pub fn proxy_runs(snapshot: &Snapshot) -> bool {
    snapshot.proxy.state == ProcessState::Running
}

/// Returns whether Start on a Stopped project also opens its address (BL 9): only while the
/// Web proxy runs, and never for a project whose processes run in a terminal window.
///
/// * `project` - the project.
/// * `snapshot` - the core's snapshot.
pub fn start_opens_browser(project: &ProjectView, snapshot: &Snapshot) -> bool {
    proxy_runs(snapshot) && project.project.behaviour.run_in != RunIn::TerminalWindow
}

/// Returns whether a Starting project's row shows Open (BL 14): under the same limits as
/// Start opening the browser. Without it the row has Stop and the menu only.
///
/// * `project` - the project.
/// * `snapshot` - the core's snapshot.
pub fn starting_row_has_open(project: &ProjectView, snapshot: &Snapshot) -> bool {
    start_opens_browser(project, snapshot)
}

/// Returns the address PenDevo opens in the browser for a project (BL 15): for a Stopped,
/// Crashed or Starting project the start page's own address,
/// `https://<domain>/__pendevo/starting`, which shows at once instead of after the proxy's
/// wait for the stopped port; for any other status, or when the proxy's routes have no start
/// page, the plain `https://<domain>/`. Tooltips keep showing the plain address.
///
/// * `project` - the project.
/// * `snapshot` - the core's snapshot.
pub fn browser_url(project: &ProjectView, snapshot: &Snapshot) -> String {
    let url = project_url(project, snapshot);
    let follows_start = matches!(
        project.status,
        ProjectStatus::Stopped | ProjectStatus::Crashed | ProjectStatus::Starting
    );
    if !follows_start || !proxy_runs(snapshot) || !snapshot.proxy.start_page {
        return url;
    }
    format!(
        "{}{}",
        url.trim_end_matches('/'),
        pendevo_core::wake::STARTING_PATH
    )
}

/// Returns the address shown in tooltips: Open's URL without its last slash.
///
/// * `project` - the project.
/// * `snapshot` - the proxy port and whether local HTTPS is on.
fn shown_url(project: &ProjectView, snapshot: &Snapshot) -> String {
    project_url(project, snapshot)
        .trim_end_matches('/')
        .to_owned()
}

/// Returns a tooltip of plain text with the address in mono.
///
/// * `before` - the text before the address.
/// * `url` - the address.
/// * `after` - the text after it.
fn tip_with_url(before: &str, url: &str, after: &str) -> LayoutJob {
    let theme = theme();
    let mut job = LayoutJob::default();
    let plain = egui::TextFormat::simple(theme.body(12.0), Color32::PLACEHOLDER);
    let mono = egui::TextFormat::simple(theme.mono(12.0), Color32::PLACEHOLDER);
    job.append(before, 0.0, plain.clone());
    job.append(url, 0.0, mono);
    job.append(after, 0.0, plain);
    job
}

/// Returns the tooltip of Start on a Stopped project.
///
/// * `project` - the project.
/// * `snapshot` - the core's snapshot.
pub fn start_tooltip(project: &ProjectView, snapshot: &Snapshot) -> LayoutJob {
    if start_opens_browser(project, snapshot) {
        tip_with_url(
            "Starts the project and opens ",
            &shown_url(project, snapshot),
            "",
        )
    } else {
        let theme = theme();
        LayoutJob::simple_singleline(
            "Starts the project".to_owned(),
            theme.body(12.0),
            Color32::PLACEHOLDER,
        )
    }
}

/// Handles a click of Start on a Stopped project: starts it and, when the Web proxy runs,
/// opens its address at once, where the start page shows the progress (BL 9).
///
/// * `project` - the project.
/// * `snapshot` - the core's snapshot.
/// * `core` - for sending commands.
pub fn start(project: &ProjectView, snapshot: &Snapshot, core: &CoreHandle) {
    core.send(Command::StartProject(project.project.name.clone()));
    if start_opens_browser(project, snapshot) {
        core.send(Command::Open(OpenTarget::Url(browser_url(
            project, snapshot,
        ))));
    }
}

/// Returns the tooltip of Restart on a Crashed project (BL 14).
///
/// * `project` - the project.
/// * `snapshot` - the core's snapshot.
pub fn restart_tooltip(project: &ProjectView, snapshot: &Snapshot) -> LayoutJob {
    if start_opens_browser(project, snapshot) {
        tip_with_url(
            "Restarts the project and opens ",
            &shown_url(project, snapshot),
            "",
        )
    } else {
        let theme = theme();
        LayoutJob::simple_singleline(
            "Restarts the project".to_owned(),
            theme.body(12.0),
            Color32::PLACEHOLDER,
        )
    }
}

/// Handles a click of Restart on a Crashed project: restarts it and, when the Web proxy runs,
/// opens its address at once, as Start does (BL 14). Restart on a running project, a restart
/// after saving settings, Restart on crash and the CLI do not come here.
///
/// * `project` - the project.
/// * `snapshot` - the core's snapshot.
/// * `core` - for sending commands.
pub fn restart(project: &ProjectView, snapshot: &Snapshot, core: &CoreHandle) {
    core.send(Command::RestartProject(project.project.name.clone()));
    if start_opens_browser(project, snapshot) {
        core.send(Command::Open(OpenTarget::Url(browser_url(
            project, snapshot,
        ))));
    }
}

/// Returns the tooltip of Open on a Starting project's row (BL 14).
///
/// * `project` - the project.
/// * `snapshot` - the core's snapshot.
pub fn starting_open_tooltip(project: &ProjectView, snapshot: &Snapshot) -> LayoutJob {
    tip_with_url(
        "Open ",
        &shown_url(project, snapshot),
        " to follow the start",
    )
}

/// Shows Start's tooltip on its button, also without a pointer in a design preview.
///
/// * `response` - the Start button.
/// * `project` - the project.
/// * `snapshot` - the core's snapshot.
/// * `preview` - show the tooltip without a pointer (design preview only).
///
/// Returns the button's response.
pub fn start_tip(
    response: egui::Response,
    project: &ProjectView,
    snapshot: &Snapshot,
    preview: bool,
) -> egui::Response {
    button_tip(response, start_tooltip(project, snapshot), preview)
}

/// Shows a tooltip on a button, also without a pointer in a design preview.
///
/// * `response` - the button.
/// * `tip` - the tooltip.
/// * `preview` - show the tooltip without a pointer (design preview only).
///
/// Returns the button's response.
pub fn button_tip(response: egui::Response, tip: LayoutJob, preview: bool) -> egui::Response {
    if preview {
        response.show_tooltip_ui(|ui| {
            ui.label(tip.clone());
        });
    }
    response.on_hover_ui(|ui| {
        ui.label(tip);
    })
}

/// Returns the tooltip of the domain link (BL 10).
///
/// * `project` - the project.
/// * `snapshot` - the core's snapshot.
fn domain_tooltip(project: &ProjectView, snapshot: &Snapshot) -> LayoutJob {
    if !proxy_runs(snapshot) {
        let theme = theme();
        return LayoutJob::simple_singleline(
            "The Web proxy is stopped".to_owned(),
            theme.body(12.0),
            Color32::PLACEHOLDER,
        );
    }
    let url = shown_url(project, snapshot);
    match project.status {
        ProjectStatus::Stopped | ProjectStatus::Crashed => {
            tip_with_url("Opens ", &url, " and starts the project")
        }
        _ => tip_with_url("Open ", &url, ""),
    }
}

/// Draws a project's domain as a link (BL 10, 11): cut with an ellipsis to a width; hovered,
/// blue and underlined with a hand pointer; a click opens the project's address. While the
/// Web proxy is stopped it is plain grey text that does nothing.
///
/// * `ui` - where to draw.
/// * `left_center` - the middle of the text's left edge.
/// * `max_width` - the widest the text may be.
/// * `project` - the project.
/// * `snapshot` - the core's snapshot.
/// * `core` - for opening the address.
/// * `preview` - draw it hovered with its tooltip (design preview only).
/// * `salt` - tells the row's link from the header's.
///
/// Returns the space the text takes.
#[allow(
    clippy::too_many_arguments,
    reason = "the link needs its place, project, snapshot, core and preview flag"
)]
pub fn domain_link(
    ui: &mut Ui,
    left_center: Pos2,
    max_width: f32,
    project: &ProjectView,
    snapshot: &Snapshot,
    core: &CoreHandle,
    preview: bool,
    salt: &str,
) -> Rect {
    let theme = theme();
    let mut job = LayoutJob::simple_singleline(
        project.project.domain.clone(),
        theme.body(12.0),
        Color32::PLACEHOLDER,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_width);
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let rect = Rect::from_min_size(
        Pos2::new(left_center.x, left_center.y - galley.size().y / 2.0),
        galley.size(),
    );
    let runs = proxy_runs(snapshot);
    let sense = if runs { Sense::click() } else { Sense::hover() };
    let response = ui.interact(
        rect,
        egui::Id::unique((salt, "project-domain", project.name())),
        sense,
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Link, runs, project.project.domain.as_str())
    });
    let hovered = runs && (preview || response.hovered());
    let color = if hovered { theme.primary } else { theme.muted };
    let painter = ui.painter();
    painter.galley(rect.min, galley, color);
    if hovered {
        painter.line_segment(
            [
                Pos2::new(rect.left(), rect.bottom() - 1.0),
                Pos2::new(rect.right(), rect.bottom() - 1.0),
            ],
            Stroke::new(1.0, theme.primary),
        );
    }
    let tip = domain_tooltip(project, snapshot);
    if preview {
        response.show_tooltip_ui(|ui| {
            ui.label(tip.clone());
        });
    }
    let mut response = response.on_hover_ui(|ui| {
        ui.label(tip);
    });
    if runs {
        response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            core.send(Command::Open(OpenTarget::Url(browser_url(
                project, snapshot,
            ))));
        }
    }
    rect
}

/// Cuts a folder path in the middle with an ellipsis so it fits a width (BL 11):
/// `D:\Clients\…portal-staging`. A path that fits stays whole.
///
/// * `ui` - for measuring.
/// * `path` - the folder.
/// * `font` - its font.
/// * `max_width` - the widest it may be.
///
/// Returns the text to show.
pub fn middle_cut(ui: &Ui, path: &str, font: &egui::FontId, max_width: f32) -> String {
    let width = |text: &str| {
        ui.fonts_mut(|fonts| {
            fonts
                .layout_no_wrap(text.to_owned(), font.clone(), Color32::PLACEHOLDER)
                .size()
                .x
        })
    };
    if width(path) <= max_width {
        return path.to_owned();
    }
    let characters: Vec<char> = path.chars().collect();
    let cut = |kept: usize| {
        let head = kept * 9 / 20;
        let tail = kept - head;
        let mut text: String = characters[..head].iter().collect();
        text.push('…');
        text.extend(&characters[characters.len() - tail..]);
        text
    };
    let mut best = "…".to_owned();
    for kept in 1..characters.len() {
        let text = cut(kept);
        if width(&text) > max_width {
            break;
        }
        best = text;
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(snapshot: &Snapshot, name: &str) -> ProjectView {
        snapshot
            .projects
            .iter()
            .find(|view| view.name() == name)
            .unwrap()
            .clone()
    }

    #[test]
    fn start_opens_the_browser_only_while_the_proxy_runs_and_not_in_a_terminal_window() {
        let mut snapshot = crate::dev::fixtures::snapshot("1.1v");
        let mut project = view(&snapshot, "wp-test");
        assert!(start_opens_browser(&project, &snapshot));
        assert_eq!(
            start_tooltip(&project, &snapshot).text,
            "Starts the project and opens https://wp-test.localhost"
        );
        project.project.behaviour.run_in = RunIn::TerminalWindow;
        assert!(!start_opens_browser(&project, &snapshot));
        assert_eq!(
            start_tooltip(&project, &snapshot).text,
            "Starts the project"
        );
        project.project.behaviour.run_in = RunIn::Logs;
        snapshot.proxy.state = ProcessState::Stopped;
        assert!(!start_opens_browser(&project, &snapshot));
        assert_eq!(
            start_tooltip(&project, &snapshot).text,
            "Starts the project"
        );
        snapshot.proxy = Default::default();
        assert!(!start_opens_browser(&project, &snapshot), "not installed");
    }

    #[test]
    fn a_starting_row_has_open_only_while_the_proxy_runs_and_not_in_a_terminal_window() {
        let mut snapshot = crate::dev::fixtures::snapshot("1.1x");
        let mut project = view(&snapshot, "shop-next");
        assert_eq!(project.status, ProjectStatus::Starting);
        assert!(starting_row_has_open(&project, &snapshot));
        assert_eq!(
            starting_open_tooltip(&project, &snapshot).text,
            "Open https://shop-next.localhost to follow the start"
        );
        project.project.behaviour.run_in = RunIn::TerminalWindow;
        assert!(!starting_row_has_open(&project, &snapshot));
        project.project.behaviour.run_in = RunIn::Logs;
        snapshot.proxy.state = ProcessState::Stopped;
        assert!(!starting_row_has_open(&project, &snapshot));
        snapshot.proxy = Default::default();
        assert!(!starting_row_has_open(&project, &snapshot), "not installed");
    }

    #[test]
    fn restart_on_a_crashed_project_opens_the_browser_only_while_the_proxy_runs() {
        let mut snapshot = crate::dev::fixtures::snapshot("1.1y");
        let mut project = view(&snapshot, "shop-next");
        assert_eq!(project.status, ProjectStatus::Crashed);
        assert!(start_opens_browser(&project, &snapshot));
        assert_eq!(
            restart_tooltip(&project, &snapshot).text,
            "Restarts the project and opens https://shop-next.localhost"
        );
        project.project.behaviour.run_in = RunIn::TerminalWindow;
        assert!(!start_opens_browser(&project, &snapshot));
        assert_eq!(
            restart_tooltip(&project, &snapshot).text,
            "Restarts the project"
        );
        project.project.behaviour.run_in = RunIn::Logs;
        snapshot.proxy.state = ProcessState::Stopped;
        assert!(!start_opens_browser(&project, &snapshot));
        assert_eq!(
            restart_tooltip(&project, &snapshot).text,
            "Restarts the project"
        );
    }

    #[test]
    fn the_domain_tooltip_follows_the_status_and_the_proxy() {
        let mut snapshot = crate::dev::fixtures::snapshot("1.1v");
        let running = view(&snapshot, "joomla-demo");
        assert_eq!(
            domain_tooltip(&running, &snapshot).text,
            "Open https://joomla-demo.localhost"
        );
        let stopped = view(&snapshot, "wp-test");
        assert_eq!(
            domain_tooltip(&stopped, &snapshot).text,
            "Opens https://wp-test.localhost and starts the project"
        );
        let crashed = view(&snapshot, "shop-next");
        assert_eq!(
            domain_tooltip(&crashed, &snapshot).text,
            "Opens https://shop-next.localhost and starts the project"
        );
        snapshot.proxy.state = ProcessState::Stopped;
        assert_eq!(
            domain_tooltip(&running, &snapshot).text,
            "The Web proxy is stopped"
        );
    }

    /// Returns the addresses a handler sent to the browser.
    ///
    /// * `snapshot` - the snapshot the handler reads.
    /// * `click` - the handler, given the snapshot and a core handle.
    fn opened(snapshot: &Snapshot, click: &dyn Fn(&Snapshot, &CoreHandle)) -> Vec<String> {
        let (sender, receiver) = std::sync::mpsc::channel();
        let core = CoreHandle::new(
            sender,
            std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
                snapshot.clone(),
            ))),
        );
        click(snapshot, &core);
        let mut urls = Vec::new();
        for command in receiver.try_iter() {
            if let Command::Open(OpenTarget::Url(url)) = command {
                urls.push(url);
            }
        }
        urls
    }

    #[test]
    fn what_follows_a_start_opens_the_start_page_address_while_the_proxy_has_it() {
        let mut snapshot = crate::dev::fixtures::snapshot("1.1v");
        let running = view(&snapshot, "joomla-demo");
        let stopped = view(&snapshot, "wp-test");
        let crashed = view(&snapshot, "shop-next");
        let mut starting = crashed.clone();
        starting.status = ProjectStatus::Starting;
        let starting_page = "https://wp-test.localhost/__pendevo/starting";
        // Start on a Stopped project, Restart on a Crashed one.
        assert_eq!(
            opened(&snapshot, &|snapshot, core| start(&stopped, snapshot, core)),
            vec![starting_page.to_owned()]
        );
        assert_eq!(
            opened(&snapshot, &|snapshot, core| restart(
                &crashed, snapshot, core
            )),
            vec!["https://shop-next.localhost/__pendevo/starting".to_owned()]
        );
        // Open on a Starting row and the domain link of Stopped, Crashed or Starting.
        assert_eq!(browser_url(&stopped, &snapshot), starting_page);
        assert_eq!(
            browser_url(&crashed, &snapshot),
            "https://shop-next.localhost/__pendevo/starting"
        );
        assert_eq!(
            browser_url(&starting, &snapshot),
            "https://shop-next.localhost/__pendevo/starting"
        );
        // A running project keeps its plain address, and so does the tooltip.
        assert_eq!(
            browser_url(&running, &snapshot),
            "https://joomla-demo.localhost/"
        );
        assert_eq!(
            start_tooltip(&stopped, &snapshot).text,
            "Starts the project and opens https://wp-test.localhost"
        );

        // Routes without the start page (no wake listener): the plain address.
        snapshot.proxy.start_page = false;
        assert_eq!(
            opened(&snapshot, &|snapshot, core| start(&stopped, snapshot, core)),
            vec!["https://wp-test.localhost/".to_owned()]
        );
        assert_eq!(
            browser_url(&starting, &snapshot),
            "https://shop-next.localhost/"
        );

        // Without the proxy, Start and Restart open nothing.
        snapshot.proxy.start_page = true;
        snapshot.proxy.state = ProcessState::Stopped;
        assert!(opened(&snapshot, &|snapshot, core| start(&stopped, snapshot, core)).is_empty());
        assert!(
            opened(&snapshot, &|snapshot, core| restart(
                &crashed, snapshot, core
            ))
            .is_empty()
        );
        assert_eq!(
            browser_url(&stopped, &snapshot),
            "https://wp-test.localhost/"
        );
    }
}
