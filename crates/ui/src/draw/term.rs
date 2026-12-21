use super::*;

/// Keep every terminal row visible while stepping through matches.
pub(super) fn find(c: &mut Canvas, v: &mut View) {
    use terminal::Task;
    let w = v.size.x;
    let compact = v.compact();
    let y = if compact { 50. } else { 0. };
    let height = if compact { 46. } else { 50. };
    let bar = rect(0., y, w, height);
    c.surface(bar, Tok::Panel, 0.);
    c.hits.push((bar, Ignore));
    c.z += 1;
    let pad = if compact { 5. } else { 12. };
    let button = if compact { 40. } else { 34. };
    let pitch = button + 4.;
    let right = w - pad;
    let start = if !compact && cfg!(target_os = "macos") {
        86.
    } else {
        pad
    };
    let title = w > 680.;
    let left = if title { start + 130. } else { start };
    let status_width = if w < 360. { 58. } else { 84. };
    let field_width = (right - left - 4. * pitch - status_width).clamp(40., 510.);
    let field = rect(left, y + (height - button) / 2., field_width, button);
    if title {
        c.label(
            rect(start, y, 128., height),
            "Find in terminal",
            Tok::Text,
            ty::strong(),
        );
    }
    v.input_rect = Some(field);
    c.field(field, true);
    c.z += 1;
    let empty = v.input.is_empty();
    let clear = !empty && field.width() > 115.;
    let text_area = rect(
        left + 10.,
        y,
        field.width() - if clear { 46. } else { 20. },
        height,
    );
    if empty {
        c.label(
            text_area,
            if compact {
                "Find…"
            } else {
                "Search screen and scrollback…"
            },
            Tok::Text3,
            ty::body(),
        );
    } else {
        let start = v
            .input
            .chars()
            .count()
            .saturating_sub((text_area.width() / 8.).max(1.) as usize);
        let suffix: String = v.input.chars().skip(start).collect();
        c.label(text_area, format!("{suffix}|"), Tok::Text, ty::body());
        if clear {
            c.icon_button(
                rect(field.max.x - 31., field.min.y + 3., 27., button - 6.),
                Icon::Close,
                "Clear",
                TerminalTask(Task::Clear),
            );
        }
    }
    let status = v.terminal.result;
    let label = if empty {
        String::new()
    } else if status.total == 0 {
        if w < 360. {
            "0 / 0".into()
        } else {
            "No results".into()
        }
    } else {
        format!(
            "{}/{}{}",
            status.current,
            status.total,
            if status.truncated { "+" } else { "" }
        )
    };
    c.label(
        rect(field.max.x + 7., y, status_width - 7., height),
        label,
        if status.total == 0 {
            Tok::Danger
        } else {
            Tok::Text
        },
        ty::strong(),
    );
    let controls = field.max.x + status_width;
    c.tool(
        rect(controls, field.min.y, button, button),
        None,
        "Aa",
        TerminalTask(Task::Case),
        ButtonKind::Ghost,
        v.terminal.exact,
    );
    for (i, (icon, help, action)) in [
        (
            Icon::ChevronUp,
            "Previous match",
            TerminalTask(Task::Step(-1)),
        ),
        (Icon::ChevronDown, "Next match", TerminalTask(Task::Step(1))),
        (Icon::Close, "Close|Esc", Dismiss),
    ]
    .into_iter()
    .enumerate()
    {
        c.icon_button(
            rect(
                controls + (i + 1) as f32 * pitch,
                field.min.y,
                button,
                button,
            ),
            icon,
            help,
            action,
        );
    }
}

pub(super) fn paste_review(c: &mut Canvas, v: &mut View) {
    let Some((_, text)) = &v.terminal.review else {
        return;
    };
    let width = (v.size.x - 24.).min(620.);
    let preview = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', " \\n\n");
    let rows = lines(&preview, width);
    let height = (v.size.y - 20.).min((128. + rows.len() as f32 * 20.).clamp(182., 365.));
    let panel = Rect::from_center_size(v.size / 2., Vec2::new(width, height));
    let x = panel.min.x;
    let y = panel.min.y;
    c.popup(panel);
    c.z += 1;
    c.label(
        rect(x + 16., y + 6., width - 32., 32.),
        "Paste may run commands",
        Tok::Text,
        ty::title(),
    );
    let content = rect(x + 12., y + 42., width - 24., height - 108.);
    c.surface(content, Tok::Field, 8.);
    let capacity = ((content.height() - 12.) / 20.).max(1.) as usize;
    v.skip = v.skip.min(rows.len().saturating_sub(capacity));
    for (i, line) in rows.iter().skip(v.skip).take(capacity).enumerate() {
        let line: String = line
            .chars()
            .map(|ch| if ch.is_control() { '�' } else { ch })
            .collect();
        c.label(
            rect(
                content.min.x + 10.,
                content.min.y + 6. + i as f32 * 20.,
                content.width() - 20.,
                20.,
            ),
            line,
            Tok::Text,
            ty::body(),
        );
    }
    let bottom = panel.max.y - 53.;
    let right = panel.max.x - 12.;
    c.label(
        rect(x + 16., bottom, width - 206., 38.),
        format!("{} / {}", (v.skip + capacity).min(rows.len()), rows.len()),
        Tok::Text3,
        ty::body(),
    );
    c.button(
        rect(right - 176., bottom, 84., 39.),
        "Cancel",
        Dismiss,
        v.choice == 0,
    );
    c.button(
        rect(right - 84., bottom, 84., 39.),
        "Paste",
        TerminalTask(terminal::Task::Paste),
        v.choice == 1,
    );
}
