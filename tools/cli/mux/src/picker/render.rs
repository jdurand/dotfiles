use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::core::session::SessionItem;
use crate::picker::footer::fit_footer;
use crate::picker::icons::Icons;
use crate::picker::preview::PreviewView;
use crate::picker::state::{InputMode, PickerState};
use crate::picker::theme::Theme;

pub struct DrawCtx<'a> {
    pub theme: &'a Theme,
    pub icons: Icons,
    pub backend: &'a str,
}

pub fn draw(frame: &mut Frame, state: &PickerState, preview: &PreviewView, ctx: &DrawCtx<'_>) {
    let area = frame.area();
    frame.render_widget(
        Block::default().style(Style::default().bg(ctx.theme.background)),
        area,
    );

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(3),
            Constraint::Length(3),
        ])
        .split(area);

    draw_query(frame, chunks[0], state, ctx);
    draw_body(frame, chunks[1], state, preview, ctx);
    draw_footer(frame, chunks[2], state, ctx);

    if state.help_visible {
        draw_help(frame, area, ctx);
    }
}

fn panel<'a>(title: Line<'a>, theme: &Theme) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.muted))
        .title(title)
        .style(Style::default().bg(theme.background).fg(theme.foreground))
}

fn draw_query(frame: &mut Frame, area: Rect, state: &PickerState, ctx: &DrawCtx<'_>) {
    let mut title_spans = vec![
        Span::styled(
            " mux ",
            Style::default()
                .fg(ctx.theme.primary)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("using {} ", ctx.backend),
            Style::default().fg(ctx.theme.muted),
        ),
    ];
    if state.loading || state.switching.is_some() {
        title_spans.push(Span::styled(
            format!("{} ", ctx.icons.spinner(state.spinner_frame)),
            Style::default().fg(ctx.theme.secondary),
        ));
    }
    if let Some(label) = state.switching_label() {
        title_spans.push(Span::styled(
            format!("{label} "),
            Style::default().fg(ctx.theme.secondary),
        ));
    } else {
        let used: usize = title_spans.iter().map(|span| span.content.width()).sum();
        let budget = (area.width as usize).saturating_sub(2).saturating_sub(used);
        if let Some(banner) = state.update.banner_for_width(budget) {
            title_spans.push(Span::styled(
                format!("{banner} "),
                Style::default()
                    .fg(ctx.theme.warning)
                    .add_modifier(Modifier::BOLD),
            ));
        }
    }
    let title = Line::from(title_spans);

    let line = match state.mode {
        InputMode::Search => Line::from(vec![
            Span::styled(
                format!(" {} ", ctx.icons.search()),
                Style::default().fg(ctx.theme.primary),
            ),
            Span::styled(
                state.query.clone(),
                Style::default().fg(ctx.theme.foreground),
            ),
            Span::styled(" ", Style::default().fg(ctx.theme.primary)),
        ]),
        InputMode::NewSession => Line::from(vec![
            Span::styled(" new  ", Style::default().fg(ctx.theme.secondary)),
            Span::styled(
                state.prompt.clone(),
                Style::default().fg(ctx.theme.foreground),
            ),
        ]),
        InputMode::Rename => Line::from(vec![
            Span::styled(" rename  ", Style::default().fg(ctx.theme.secondary)),
            Span::styled(
                state.prompt.clone(),
                Style::default().fg(ctx.theme.foreground),
            ),
        ]),
        InputMode::ConfirmKill => Line::from(Span::styled(
            format!(
                " kill {}?   enter/^x confirm   esc cancel",
                state.pending_name.as_deref().unwrap_or("session")
            ),
            Style::default().fg(ctx.theme.error),
        )),
    };

    frame.render_widget(Paragraph::new(line).block(panel(title, ctx.theme)), area);
}

fn draw_body(
    frame: &mut Frame,
    area: Rect,
    state: &PickerState,
    preview: &PreviewView,
    ctx: &DrawCtx<'_>,
) {
    if state.preview_enabled && area.width >= 60 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(46), Constraint::Percentage(54)])
            .split(area);
        draw_list(frame, cols[0], state, ctx);
        draw_preview(frame, cols[1], preview, state, ctx);
    } else {
        draw_list(frame, area, state, ctx);
    }
}

fn draw_list(frame: &mut Frame, area: Rect, state: &PickerState, ctx: &DrawCtx<'_>) {
    let inner_height = area.height.saturating_sub(2) as usize;
    let inner_width = area.width.saturating_sub(2) as usize;
    let start = state
        .selected
        .saturating_sub(inner_height.saturating_sub(1));
    let mut lines = Vec::new();
    if state.matches.is_empty() {
        let message = if state.loading {
            format!(
                "{}  finding sessions",
                ctx.icons.spinner(state.spinner_frame)
            )
        } else if state.query.is_empty() {
            "no sessions".into()
        } else {
            "no matches".into()
        };
        lines.push(Line::from(Span::styled(
            message,
            Style::default().fg(ctx.theme.muted),
        )));
    } else {
        for (visible_index, ranked) in state
            .matches
            .iter()
            .enumerate()
            .skip(start)
            .take(inner_height)
        {
            let item = &state.items[ranked.index];
            let switching_here = state
                .switching
                .as_ref()
                .is_some_and(|switching| switching.name == item.name);
            lines.push(session_line(
                item,
                visible_index == state.selected || switching_here,
                &ranked.indices,
                inner_width,
                ctx,
                state.switching.is_some() && !switching_here,
            ));
        }
    }

    let count = format!(" {}/{} ", state.matches.len(), state.items.len());
    let title = Line::from(vec![
        Span::styled(" sessions ", Style::default().fg(ctx.theme.foreground)),
        Span::styled(count, Style::default().fg(ctx.theme.muted)),
    ]);
    frame.render_widget(Paragraph::new(lines).block(panel(title, ctx.theme)), area);
}

fn session_line(
    item: &SessionItem,
    selected: bool,
    indices: &[u32],
    width: usize,
    ctx: &DrawCtx<'_>,
    dimmed: bool,
) -> Line<'static> {
    let bg = if selected {
        ctx.theme.highlight
    } else {
        ctx.theme.background
    };
    let icon = ctx.icons.session(item, ctx.backend);
    let icon_color = if dimmed {
        ctx.theme.muted
    } else {
        session_color(item, ctx.theme)
    };
    let mut spans = vec![
        Span::styled(" ", Style::default().bg(bg)),
        Span::styled(format!("{icon} "), Style::default().fg(icon_color).bg(bg)),
    ];
    spans.extend(highlighted_name(
        item,
        indices,
        selected && !dimmed,
        dimmed,
        ctx,
        bg,
    ));
    if !["recent", "active", "scratch"].contains(&item.plugin_name.as_str()) {
        spans.push(Span::styled(
            format!("  {}", item.plugin_name),
            Style::default().fg(ctx.theme.muted).bg(bg),
        ));
    }
    let used: usize = spans.iter().map(|span| span.content.chars().count()).sum();
    if used < width {
        spans.push(Span::styled(
            " ".repeat(width - used),
            Style::default().bg(bg),
        ));
    }
    Line::from(spans)
}

fn highlighted_name(
    item: &SessionItem,
    indices: &[u32],
    selected: bool,
    dimmed: bool,
    ctx: &DrawCtx<'_>,
    bg: ratatui::style::Color,
) -> Vec<Span<'static>> {
    let base = if selected {
        Style::default()
            .fg(ctx.theme.foreground)
            .bg(bg)
            .add_modifier(Modifier::BOLD)
    } else if dimmed {
        Style::default().fg(ctx.theme.muted).bg(bg)
    } else {
        Style::default().fg(ctx.theme.foreground).bg(bg)
    };
    let hit = Style::default()
        .fg(ctx.theme.primary)
        .bg(bg)
        .add_modifier(Modifier::BOLD);
    if indices.is_empty() {
        return vec![Span::styled(item.name.clone(), base)];
    }
    let chars: Vec<char> = item.name.chars().collect();
    let mut spans = Vec::new();
    let mut current = String::new();
    let mut current_hit = false;
    for (i, ch) in chars.iter().enumerate() {
        let is_hit = indices.contains(&(i as u32));
        if !current.is_empty() && is_hit != current_hit {
            spans.push(Span::styled(
                current.clone(),
                if current_hit { hit } else { base },
            ));
            current.clear();
        }
        current_hit = is_hit;
        current.push(*ch);
    }
    if !current.is_empty() {
        spans.push(Span::styled(current, if current_hit { hit } else { base }));
    }
    spans
}

fn session_color(item: &SessionItem, theme: &Theme) -> ratatui::style::Color {
    if item.name.contains(" (remote:") {
        return theme.accent;
    }
    match item.plugin_name.as_str() {
        "recent" => theme.warning,
        "worktree" => theme.success,
        "scratch" => theme.secondary,
        "tmuxinator" => theme.muted,
        _ if item.is_current => theme.primary,
        _ => theme.success,
    }
}

fn draw_preview(
    frame: &mut Frame,
    area: Rect,
    preview: &PreviewView,
    state: &PickerState,
    ctx: &DrawCtx<'_>,
) {
    let mut lines = Vec::new();
    if preview.name.is_empty() {
        lines.push(Line::from(Span::styled(
            if state.loading {
                "waiting for a session"
            } else {
                "select a session"
            },
            Style::default().fg(ctx.theme.muted),
        )));
    } else {
        let item = state.selected_item();
        let icon = item
            .map(|item| ctx.icons.session(item, ctx.backend))
            .unwrap_or(" ");
        lines.push(Line::from(vec![
            Span::styled(format!(" {icon} "), Style::default().fg(ctx.theme.primary)),
            Span::styled(
                preview.name.clone(),
                Style::default()
                    .fg(ctx.theme.foreground)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  {} ", preview.badge),
                Style::default()
                    .fg(ctx.theme.background)
                    .bg(ctx.theme.primary),
            ),
            Span::styled(
                format!(" {} ", preview.plugin),
                Style::default().fg(ctx.theme.muted),
            ),
        ]));
        if let Some(path) = &preview.path {
            lines.push(Line::from(vec![
                Span::styled(
                    format!(" {}  ", ctx.icons.folder()),
                    Style::default().fg(ctx.theme.muted),
                ),
                Span::styled(path.clone(), Style::default().fg(ctx.theme.muted)),
            ]));
        }
        if let Some(git) = &preview.git {
            lines.push(Line::from(vec![
                Span::styled(
                    format!(" {}  ", ctx.icons.branch()),
                    Style::default().fg(ctx.theme.success),
                ),
                Span::styled(git.clone(), Style::default().fg(ctx.theme.success)),
            ]));
        }
        if !preview.windows.is_empty() {
            lines.push(Line::from(""));
            for window in &preview.windows {
                lines.push(Line::from(vec![
                    Span::styled(
                        format!(" {}  ", ctx.icons.window()),
                        Style::default().fg(ctx.theme.accent),
                    ),
                    Span::styled(window.clone(), Style::default().fg(ctx.theme.foreground)),
                ]));
            }
        }
        if !preview.snapshot.is_empty() {
            lines.push(Line::from(Span::styled(
                format!(" {}  pane", ctx.icons.terminal()),
                Style::default().fg(ctx.theme.muted),
            )));
            for line in &preview.snapshot {
                lines.push(Line::from(Span::styled(
                    format!("  {line}"),
                    Style::default().fg(ctx.theme.foreground),
                )));
            }
        }
    }

    let title = Line::from(Span::styled(
        " preview ",
        Style::default().fg(ctx.theme.foreground),
    ));
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(panel(title, ctx.theme)),
        area,
    );
}

fn draw_footer(frame: &mut Frame, area: Rect, state: &PickerState, ctx: &DrawCtx<'_>) {
    let width = area.width as usize;
    let chips = if state.mode == InputMode::ConfirmKill {
        crate::picker::footer::fit_confirm_footer(width, ctx.icons)
    } else {
        fit_footer(width, ctx.icons)
    };
    let mut spans = Vec::new();
    let spinner = ctx.icons.spinner(state.spinner_frame);
    let update_status = state.update.status_text(spinner);
    if state.switching.is_some() {
        let help = chips.iter().find(|chip| chip.required);
        let help_width = help.map(|chip| chip.text.width()).unwrap_or(0);
        let hint = truncate_to_width("esc cancel", width.saturating_sub(help_width));
        spans.push(Span::styled(
            hint,
            Style::default()
                .fg(ctx.theme.muted)
                .bg(ctx.theme.background),
        ));
        if let Some(help) = help {
            spans.push(Span::styled(
                help.text.clone(),
                Style::default()
                    .fg(ctx.theme.foreground)
                    .bg(ctx.theme.highlight)
                    .add_modifier(Modifier::BOLD),
            ));
        }
    } else if let Some(status) = update_status.as_deref().or(state.status.as_deref()) {
        let help = chips.iter().find(|chip| chip.required);
        let help_width = help.map(|chip| chip.text.width()).unwrap_or(0);
        let status_budget = width.saturating_sub(help_width);
        let shown = truncate_to_width(status, status_budget);
        let color = if state.update.transient_error && update_status.is_some() {
            ctx.theme.error
        } else {
            ctx.theme.warning
        };
        spans.push(Span::styled(
            shown,
            Style::default().fg(color).bg(ctx.theme.background),
        ));
        if let Some(help) = help {
            spans.push(Span::styled(
                help.text.clone(),
                Style::default()
                    .fg(ctx.theme.foreground)
                    .bg(ctx.theme.highlight)
                    .add_modifier(Modifier::BOLD),
            ));
        }
    } else {
        for chip in chips {
            spans.push(Span::styled(
                chip.text,
                Style::default()
                    .fg(ctx.theme.foreground)
                    .bg(ctx.theme.highlight)
                    .add_modifier(Modifier::BOLD),
            ));
        }
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(ctx.theme.background)),
        area,
    );
}

fn draw_help(frame: &mut Frame, area: Rect, ctx: &DrawCtx<'_>) {
    let popup = centered(area, 62, 19);
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Block::default().style(Style::default().bg(ctx.theme.surface)),
        popup,
    );
    let rows = [
        (ctx.icons.enter(), "enter", "switch to the selected session"),
        (ctx.icons.kill(), "^x", "kill session; enter or ^x confirms"),
        (ctx.icons.rename(), "^r", "rename session"),
        (ctx.icons.new_session(), "^n", "create a new session"),
        (ctx.icons.start(), "^s", "start an inactive project"),
        (ctx.icons.preview(), "^p", "toggle preview"),
        (ctx.icons.update(), "^u", "check for or install an update"),
        (ctx.icons.help(), "?", "show every shortcut"),
        (ctx.icons.close(), "esc", "close the picker"),
        ("", "^j/^k", "move selection"),
        ("", "type", "filter; ? opens help and is not typed"),
    ];
    let mut lines = Vec::new();
    for (icon, key, label) in rows {
        lines.push(Line::from(vec![
            Span::styled(
                format!(" {icon} {key:<7} "),
                Style::default()
                    .fg(ctx.theme.background)
                    .bg(ctx.theme.primary),
            ),
            Span::styled(
                format!("  {label}"),
                Style::default().fg(ctx.theme.foreground),
            ),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        format!(
            " {} previous   {} current   {} worktree   {} remote",
            ctx.icons.session(
                &SessionItem::new(
                    "x".into(),
                    "recent".into(),
                    0,
                    crate::core::session::SessionMetadata::new("recent".into())
                ),
                ctx.backend
            ),
            ctx.icons.session(
                &{
                    let mut item = SessionItem::new(
                        "x".into(),
                        "active".into(),
                        10,
                        crate::core::session::SessionMetadata::new("active".into()),
                    );
                    item.is_current = true;
                    item
                },
                ctx.backend
            ),
            ctx.icons.session(
                &SessionItem::new(
                    "x".into(),
                    "worktree".into(),
                    5,
                    crate::core::session::SessionMetadata::new("worktree".into())
                ),
                ctx.backend
            ),
            ctx.icons.session(
                &SessionItem::new(
                    "x (remote:studio)".into(),
                    "active".into(),
                    10,
                    crate::core::session::SessionMetadata::new("active".into())
                ),
                ctx.backend
            ),
        ),
        Style::default().fg(ctx.theme.muted),
    )));

    let title = Line::from(Span::styled(
        " help ",
        Style::default().fg(ctx.theme.primary),
    ));
    frame.render_widget(
        Paragraph::new(lines)
            .block(panel(title, ctx.theme).border_style(Style::default().fg(ctx.theme.primary))),
        popup,
    );
}

/// Truncate `text` to `budget` terminal columns. Wide characters count as two
/// columns. A zero budget returns an empty string with no ellipsis.
pub(crate) fn truncate_to_width(text: &str, budget: usize) -> String {
    if text.width() <= budget {
        return text.to_string();
    }
    if budget == 0 {
        return String::new();
    }
    let ellipsis = "…";
    let ellipsis_width = ellipsis.width();
    if budget < ellipsis_width {
        return String::new();
    }
    let room = budget - ellipsis_width;
    let mut shown = String::new();
    let mut used = 0usize;
    for ch in text.chars() {
        let width = ch.width().unwrap_or(0);
        if used + width > room {
            break;
        }
        shown.push(ch);
        used += width;
    }
    shown.push_str(ellipsis);
    shown
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width.saturating_sub(2));
    let height = height.min(area.height.saturating_sub(2));
    Rect {
        x: area.x + (area.width.saturating_sub(width)) / 2,
        y: area.y + (area.height.saturating_sub(height)) / 2,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::truncate_to_width;
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn truncates_status_by_display_width() {
        let status = "started 项目项目项目";
        let shown = truncate_to_width(status, 12);
        assert!(shown.width() <= 12, "{shown:?} width {}", shown.width());
        assert!(shown.ends_with('…'));
        assert_eq!(truncate_to_width(status, 0), "");
        assert_eq!(truncate_to_width("ok", 8), "ok");
    }
}
