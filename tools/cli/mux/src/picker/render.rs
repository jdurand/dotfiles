use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;

use crate::core::session::SessionItem;
use crate::picker::state::{InputMode, PickerState};

pub fn draw(frame: &mut Frame, state: &PickerState, preview: &str, backend: &str) {
    let area = frame.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(3),
            Constraint::Length(2),
        ])
        .split(area);

    draw_query(frame, chunks[0], state, backend);
    draw_body(frame, chunks[1], state, preview);
    draw_footer(frame, chunks[2], state);

    if state.help_visible {
        draw_help(frame, area);
    }
}

fn draw_query(frame: &mut Frame, area: Rect, state: &PickerState, backend: &str) {
    let title = if state.loading {
        format!(" mux  {backend}  loading ")
    } else {
        format!(" mux  {backend} ")
    };
    let prompt = match state.mode {
        InputMode::Search => format!("> {}", state.query),
        InputMode::NewSession => format!("new session: {}", state.prompt),
        InputMode::Rename => format!("rename: {}", state.prompt),
        InputMode::ConfirmKill => format!(
            "kill {}?  enter confirm  esc cancel",
            state.pending_name.as_deref().unwrap_or("session")
        ),
    };
    let widget = Paragraph::new(prompt).block(
        Block::default()
            .borders(Borders::ALL)
            .title(title)
            .border_style(Style::default().fg(Color::Cyan)),
    );
    frame.render_widget(widget, area);
}

fn draw_body(frame: &mut Frame, area: Rect, state: &PickerState, preview: &str) {
    if state.preview_enabled && area.width >= 60 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
            .split(area);
        draw_list(frame, cols[0], state);
        draw_preview(frame, cols[1], preview);
    } else {
        draw_list(frame, area, state);
    }
}

fn draw_list(frame: &mut Frame, area: Rect, state: &PickerState) {
    let inner_height = area.height.saturating_sub(2) as usize;
    let start = state
        .selected
        .saturating_sub(inner_height.saturating_sub(1));
    let mut lines = Vec::new();
    if state.matches.is_empty() {
        let message = if state.loading {
            "finding sessions…"
        } else if state.query.is_empty() {
            "no sessions"
        } else {
            "no matches"
        };
        lines.push(Line::from(Span::styled(
            message,
            Style::default().fg(Color::DarkGray),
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
            lines.push(session_line(
                item,
                visible_index == state.selected,
                &ranked.indices,
            ));
        }
    }
    let widget =
        Paragraph::new(lines).block(Block::default().borders(Borders::ALL).title(" sessions "));
    frame.render_widget(widget, area);
}

fn session_line(item: &SessionItem, selected: bool, indices: &[u32]) -> Line<'static> {
    let icon = display_icon(item);
    let color = display_color(item);
    let mut spans = vec![
        Span::styled(
            if selected { "› " } else { "  " },
            Style::default().fg(Color::Cyan),
        ),
        Span::styled(format!("{icon} "), Style::default().fg(color)),
    ];
    spans.extend(highlighted_name(&item.name, indices, selected));
    if !["recent", "active", "scratch"].contains(&item.plugin_name.as_str()) {
        spans.push(Span::styled(
            format!(" ({})", item.plugin_name),
            Style::default().fg(Color::DarkGray),
        ));
    }
    Line::from(spans)
}

fn highlighted_name(name: &str, indices: &[u32], selected: bool) -> Vec<Span<'static>> {
    let base = if selected {
        Style::default()
            .fg(Color::White)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Gray)
    };
    if indices.is_empty() {
        return vec![Span::styled(name.to_string(), base)];
    }
    let chars: Vec<char> = name.chars().collect();
    let mut spans = Vec::new();
    let mut current = String::new();
    let mut current_hit = false;
    for (i, ch) in chars.iter().enumerate() {
        let hit = indices.contains(&(i as u32));
        if !current.is_empty() && hit != current_hit {
            spans.push(Span::styled(
                current.clone(),
                if current_hit {
                    base.fg(Color::Yellow).add_modifier(Modifier::BOLD)
                } else {
                    base
                },
            ));
            current.clear();
        }
        current_hit = hit;
        current.push(*ch);
    }
    if !current.is_empty() {
        spans.push(Span::styled(
            current,
            if current_hit {
                base.fg(Color::Yellow).add_modifier(Modifier::BOLD)
            } else {
                base
            },
        ));
    }
    spans
}

fn display_icon(item: &SessionItem) -> &'static str {
    if item.name.contains(" (remote:") {
        return "↗";
    }
    if item.is_current {
        "→"
    } else {
        match item.plugin_name.as_str() {
            "recent" => "★",
            "active" => "●",
            "worktree" if item.is_active => "●",
            "worktree" => "○",
            "scratch" if item.name == "assistant-terminal" => "󰚩",
            "scratch" if item.name == "quick-terminal" => "󰆍",
            "scratch" => "󱗽",
            "tmuxinator" => "●",
            _ => "●",
        }
    }
}

fn display_color(item: &SessionItem) -> Color {
    if item.name.contains(" (remote:") {
        return Color::Cyan;
    }
    match item.plugin_name.as_str() {
        "recent" => Color::Yellow,
        "active" => Color::Green,
        "worktree" => Color::Blue,
        "scratch" if item.is_active => Color::Green,
        "scratch" => Color::Blue,
        "tmuxinator" => Color::DarkGray,
        _ => Color::Green,
    }
}

fn draw_preview(frame: &mut Frame, area: Rect, preview: &str) {
    let widget = Paragraph::new(preview.to_string())
        .wrap(Wrap { trim: false })
        .block(Block::default().borders(Borders::ALL).title(" preview "));
    frame.render_widget(widget, area);
}

fn draw_footer(frame: &mut Frame, area: Rect, state: &PickerState) {
    let hint = if let Some(status) = &state.status {
        status.clone()
    } else {
        "enter switch   ^x kill   ^r rename   ^n new   ^s start   ^p preview   ? help   esc close"
            .to_string()
    };
    let widget = Paragraph::new(hint).style(Style::default().fg(Color::DarkGray));
    frame.render_widget(widget, area);
}

fn draw_help(frame: &mut Frame, area: Rect) {
    let popup = centered(area, 64, 16);
    frame.render_widget(Clear, popup);
    let text = "\
enter     switch to the selected session
^x        kill session
^r        rename session
^n        create a new session
^s        start an inactive project in the background
^p        toggle preview
?         close this help
esc       close the picker

★ previous    ● active    → current    ○ worktree    ↗ remote";
    let widget = Paragraph::new(text).block(
        Block::default()
            .borders(Borders::ALL)
            .title(" help ")
            .border_style(Style::default().fg(Color::Cyan)),
    );
    frame.render_widget(widget, popup);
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
