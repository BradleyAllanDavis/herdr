//! One folded line per workstream in the expanded agent panel.
//!
//! An agent view whose first sort key is the token `ord` asks for it: panes are gathered by their
//! `stream` token, streams in order of first appearance, and each stream is one line until clicked.
//! Presentation only: to the server this is an ordinary token sort. The collapsed sidebar, the
//! mobile list and keyboard navigation stay flat.

use std::collections::HashSet;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};

use super::agent_sidebar::AgentRow;
use super::*;
use crate::api::schema::{AgentStatus, AgentViewSortField};

/// Where panes without a `stream` token go.
const OTHER: &str = "other";

/// The line for one stream. It owns its strings because the rows it was summed from are moved into
/// the list (or dropped, when folded) straight after.
pub(super) struct StreamLine {
    pub(super) name: String,
    pub(super) opened: bool,
    count: usize,
    status: AgentStatus,
    need: Option<String>,
    focused: bool,
    stale: bool,
}

pub(super) enum StreamEntry<T> {
    Line(StreamLine),
    Agent(T),
}

/// `Some(opened)` when the shown machine's agent view asks for stream lines. Never without a
/// mouse: a folded line can only be opened by clicking it.
pub(super) fn opened_if_grouped<'a>(
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &ClientShellConfig,
    opened: &'a HashSet<String>,
) -> Option<&'a HashSet<String>> {
    let asked = matches!(
        super::aggregate_navigation::active_agent_view(endpoints, active_endpoint_id, config),
        Some(Ok(Some(view))) if matches!(
            view.sort.first().map(|sort| &sort.field),
            Some(AgentViewSortField::Token { token }) if token == "ord"
        )
    );
    (asked && config.mouse_capture).then_some(opened)
}

pub(super) fn stream_name(row: &AgentRow) -> &str {
    row.stream.as_deref().unwrap_or(OTHER)
}

/// Turn rows into stream lines, each followed by its rows when opened. Rows pass through unchanged
/// when `opened` is `None`, or when no row has a stream (nothing is labelling panes, and one
/// "other" line would hide them all).
///
/// `agent` returns a row and whether it is a disconnected machine's cached copy.
pub(super) fn fold<T>(
    rows: Vec<T>,
    opened: Option<&HashSet<String>>,
    agent: impl Fn(&T) -> (&AgentRow, bool),
) -> Vec<StreamEntry<T>> {
    let Some(opened) = opened.filter(|_| rows.iter().any(|row| agent(row).0.stream.is_some()))
    else {
        return rows.into_iter().map(StreamEntry::Agent).collect();
    };
    let mut groups: Vec<(StreamLine, Vec<T>)> = Vec::new();
    for row in rows {
        let (info, stale) = agent(&row);
        let name = stream_name(info);
        let index = groups
            .iter()
            .position(|(line, _)| line.name == name)
            .unwrap_or_else(|| {
                let line = StreamLine {
                    name: name.to_owned(),
                    opened: opened.contains(name),
                    count: 0,
                    status: AgentStatus::Unknown,
                    need: None,
                    focused: false,
                    stale: true,
                };
                groups.push((line, Vec::new()));
                groups.len() - 1
            });
        let line = &mut groups[index].0;
        line.count += 1;
        line.focused |= info.focused;
        // Cached rows only speak for a stream that has no live one.
        if line.stale && !stale {
            line.stale = false;
            line.status = AgentStatus::Unknown;
            line.need = None;
        }
        if line.stale == stale {
            // The worst status, not the first row's: the sort token can lag a status change.
            if status_priority(info.status) > status_priority(line.status) {
                line.status = info.status;
            }
            if line.need.is_none() {
                // The state icon already says running or idle.
                line.need = info
                    .need
                    .clone()
                    .filter(|need| !matches!(need.as_str(), "running" | "idle"));
            }
        }
        groups[index].1.push(row);
    }
    groups
        .into_iter()
        .flat_map(|(line, members)| {
            let shown = if line.opened { members } else { Vec::new() };
            std::iter::once(StreamEntry::Line(line))
                .chain(shown.into_iter().map(StreamEntry::Agent))
        })
        .collect()
}

/// `▸ ● money (3) do: btc storage step`
pub(super) fn render_line(
    buffer: &mut Buffer,
    rect: Rect,
    line: &StreamLine,
    config: &ClientShellConfig,
) {
    let palette = &config.palette;
    let dim = Style::default().fg(palette.overlay0);
    let marker = if line.opened { " ▾ " } else { " ▸ " };
    let mut spans = vec![
        Span::styled(marker, dim),
        Span::styled(
            status_icon(line.status, config.status_indicators),
            Style::default().fg(status_color(line.status, palette)),
        ),
        Span::raw(" "),
        Span::styled(
            line.name.as_str(),
            Style::default()
                .fg(palette.subtext0)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!(" ({})", line.count), dim),
    ];
    if let Some(need) = &line.need {
        let used: usize = spans.iter().map(Span::width).sum();
        spans.push(Span::styled(
            format!(
                " {}",
                crate::ui::truncate_end(need, (rect.width as usize).saturating_sub(used + 1))
            ),
            Style::default().fg(palette.subtext0),
        ));
    }
    let style = if line.focused {
        Style::default().bg(palette.active_row_bg)
    } else {
        Style::default()
    };
    Paragraph::new(Line::from(spans))
        .style(style)
        .render(rect, buffer);
    if line.stale {
        buffer.set_style(rect, dim.add_modifier(Modifier::DIM));
    }
}

/// The part of a list row an agent is drawn in under its stream line.
pub(super) fn indented(rect: Rect) -> Rect {
    let indent = 2.min(rect.width);
    Rect {
        x: rect.x + indent,
        width: rect.width - indent,
        ..rect
    }
}

impl ClientShellState {
    pub(super) fn handle_stream_click(
        &mut self,
        point: (u16, u16),
        outcome: &mut ClientShellInput,
    ) -> bool {
        let Some((_, name)) = self
            .hits
            .streams
            .iter()
            .find(|(rect, _)| super::contains(*rect, point))
        else {
            return false;
        };
        if !self.opened_streams.remove(name) {
            self.opened_streams.insert(name.clone());
        }
        outcome.repaint = true;
        true
    }
}
