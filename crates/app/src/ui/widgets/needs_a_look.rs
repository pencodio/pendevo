// 1.1t, 1.3o, 1.3p, 1.3pb: what the project check found, shared by the row mark, the band and the dialog.

//! The pieces of the project check (design updates BA) that the row mark, the band on the
//! project page and the "needs a look" dialog share: which problems each of them counts, the
//! "(+N more)" summary and the amber triangle with its white "!".

use eframe::egui::{Color32, Painter, Pos2, Shape, Stroke, Vec2};
use pendevo_core::api::ProjectView;
use pendevo_core::project_check::{Problem, ProblemCode, Severity};

/// Returns the problems of a project, without its notes, in the order the check gave them.
///
/// * `view` - the project.
pub fn problems(view: &ProjectView) -> Vec<&Problem> {
    view.problems
        .iter()
        .filter(|problem| problem.severity == Severity::Problem)
        .collect()
}

/// Returns the notes of a project, in the order the check gave them.
///
/// * `view` - the project.
pub fn notes(view: &ProjectView) -> Vec<&Problem> {
    view.problems
        .iter()
        .filter(|problem| problem.severity == Severity::Note)
        .collect()
}

/// Returns the problems the row mark counts: the problems without the port line of a start
/// that timed out, which the row already tells with its "No HTTP answer" warning.
///
/// * `view` - the project.
pub fn row_problems(view: &ProjectView) -> Vec<&Problem> {
    problems(view)
        .into_iter()
        .filter(|problem| problem.code != ProblemCode::StartPort)
        .collect()
}

/// Returns the first line of a list and " (+N more)" for the others: "The web root has no
/// index file (+3 more)".
///
/// * `list` - the problems or the notes; must not be empty.
///
/// Returns the summary, or an empty text for an empty list.
pub fn summary(list: &[&Problem]) -> String {
    let Some(first) = list.first() else {
        return String::new();
    };
    if list.len() > 1 {
        format!("{} (+{} more)", first.text, list.len() - 1)
    } else {
        first.text.clone()
    }
}

/// Returns the tooltip of the row mark: "Needs a look: <first problem> (+N more)".
///
/// * `list` - the problems the row mark counts.
pub fn row_tooltip(list: &[&Problem]) -> String {
    format!("Needs a look: {}", summary(list))
}

/// Paints the amber warning triangle with a white "!" (the row mark's and the dialog's icon).
///
/// * `painter` - where to paint.
/// * `center` - the middle of the icon.
/// * `size` - the icon's width and height in points.
/// * `fill` - the triangle's colour.
pub fn paint_warn_triangle(painter: &Painter, center: Pos2, size: f32, fill: Color32) {
    // The icon's points in a 256-unit box, as in the design's SVG.
    let scale = size / 256.0;
    let origin = center - Vec2::splat(size / 2.0);
    let point = |x: f32, y: f32| origin + Vec2::new(x * scale, y * scale);
    painter.add(Shape::convex_polygon(
        vec![point(128.0, 30.0), point(234.0, 214.0), point(22.0, 214.0)],
        fill,
        Stroke::NONE,
    ));
    let white = Color32::WHITE;
    painter.line_segment(
        [point(128.0, 100.0), point(128.0, 146.0)],
        Stroke::new(22.0 * scale, white),
    );
    painter.circle_filled(point(128.0, 184.0), 13.0 * scale, white);
}
