use super::render::put_text;
use super::stream_groups::{self, StreamEntry, StreamLine};
use super::*;

pub(super) fn render_collapsed(
    buffer: &mut Buffer,
    area: Rect,
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &ClientShellConfig,
    hits: &mut ShellHitMap,
) {
    let rows = agent_rows(endpoints, active_endpoint_id, config, false);
    for (index, row) in rows.into_iter().take(area.height as usize).enumerate() {
        let rect = Rect::new(area.x, area.y + index as u16, area.width, 1);
        if row.agent.focused {
            buffer.set_style(rect, Style::default().bg(config.palette.active_row_bg));
        }
        let initial = row.machine_label.chars().next().unwrap_or('?');
        put_text(
            buffer,
            rect.x,
            rect.y,
            rect.width,
            &format!(
                "{initial}{}",
                status_icon(row.agent.status, config.status_indicators)
            ),
            Style::default()
                .fg(if row.stale {
                    config.palette.overlay0
                } else {
                    status_color(row.agent.status, &config.palette)
                })
                .add_modifier(if row.stale {
                    Modifier::DIM
                } else {
                    Modifier::empty()
                }),
        );
        hits.endpoint_agents
            .push((rect, row.endpoint_id, row.agent.pane_id));
    }
}

pub(super) fn render_expanded(
    buffer: &mut Buffer,
    area: Rect,
    agent_view_label: Option<&str>,
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &ClientShellConfig,
    opened_streams: &HashSet<String>,
    agent_scroll: &mut usize,
    hits: &mut ShellHitMap,
) {
    let agent_view_label = config.shown_view_label(agent_view_label);
    if !super::agent_sidebar::render_agent_panel_header(
        buffer,
        area,
        agent_view_label,
        config,
        hits,
    ) {
        return;
    }
    let opened_streams =
        stream_groups::opened_if_grouped(endpoints, active_endpoint_id, config, opened_streams);
    let rows = agent_rows(
        endpoints,
        active_endpoint_id,
        config,
        opened_streams.is_some(),
    );
    let entries = list_entries(
        rows,
        super::machine_groups::wants_headers(endpoints, active_endpoint_id, config),
        opened_streams,
    );
    let grouped = matches!(entries.first(), Some(ListEntry::Stream(_)));
    super::agent_sidebar::render_agent_list(
        buffer,
        area,
        &entries,
        agent_view_label.map(|_| " no matching agents"),
        config,
        agent_scroll,
        hits,
        |entry| match entry {
            ListEntry::Header { .. } | ListEntry::Stream(_) => 1,
            ListEntry::Agent(row) => row.agent.rows.len(),
        },
        |buffer, rect, entry, hits| {
            let row = match entry {
                // Headers register no hit area, so clicks on them fall through.
                ListEntry::Header { label, stale } => {
                    super::machine_groups::render_machine_header(
                        buffer, rect, label, *stale, config,
                    );
                    return;
                }
                ListEntry::Stream(line) => {
                    stream_groups::render_line(buffer, rect, line, config);
                    hits.streams.push((rect, line.name.clone()));
                    return;
                }
                ListEntry::Agent(row) => row,
            };
            let drawn = if grouped {
                stream_groups::indented(rect)
            } else {
                rect
            };
            super::agent_sidebar::render_agent_row(buffer, drawn, &row.agent, config);
            if row.stale {
                buffer.set_style(
                    rect,
                    Style::default()
                        .fg(config.palette.overlay0)
                        .add_modifier(Modifier::DIM),
                );
            }
            hits.endpoint_agents
                .push((rect, row.endpoint_id.clone(), row.agent.pane_id.clone()));
        },
    );
}

impl ClientShellState {
    pub(super) fn reveal_endpoint_agent(
        &mut self,
        endpoint_id: &ClientEndpointId,
        pane_id: &str,
        body_height: u16,
    ) {
        if body_height == 0 {
            return;
        }
        // Same entries the panel renders, so headers and folded streams count toward
        // the scroll metrics and the target index matches what is on screen.
        let opened_streams = stream_groups::opened_if_grouped(
            &self.endpoints,
            &self.active_endpoint_id,
            &self.config,
            &self.opened_streams,
        );
        let rows = agent_rows(
            &self.endpoints,
            &self.active_endpoint_id,
            &self.config,
            opened_streams.is_some(),
        );
        let is_target = |row: &EndpointAgentRow| {
            &row.endpoint_id == endpoint_id && row.agent.pane_id == pane_id
        };
        let Some(stream) = rows
            .iter()
            .find(|row| is_target(row))
            .map(|row| stream_groups::stream_name(&row.agent).to_owned())
        else {
            return;
        };
        let entries = list_entries(
            rows,
            super::machine_groups::wants_headers(
                &self.endpoints,
                &self.active_endpoint_id,
                &self.config,
            ),
            opened_streams,
        );
        // A folded target is revealed as its stream line.
        let Some(target) = entries.iter().position(|entry| match entry {
            ListEntry::Agent(row) => is_target(row),
            ListEntry::Stream(line) => !line.opened && line.name == stream,
            ListEntry::Header { .. } => false,
        }) else {
            return;
        };
        let heights = entries
            .iter()
            .map(|entry| match entry {
                ListEntry::Header { .. } | ListEntry::Stream(_) => 1,
                ListEntry::Agent(row) => row.agent.rows.len().max(1).min(u16::MAX as usize) as u16,
            })
            .collect::<Vec<_>>();
        let mut gaps = vec![self.config.agents.row_gap; entries.len()];
        if let Some(last) = gaps.last_mut() {
            *last = 0;
        }
        self.agent_scroll = super::scroll::list_scroll_start_to_reveal(
            &heights,
            &gaps,
            body_height,
            self.agent_scroll,
            target,
        );
    }
}

/// One entry of the expanded agent list: a machine header, a stream line or an agent.
enum ListEntry {
    Header { label: String, stale: bool },
    Stream(StreamLine),
    Agent(EndpointAgentRow),
}

/// Wrap rows as list entries, opening a header whenever the endpoint changes.
/// Headers are only drawn when every endpoint's rows form one contiguous run
/// (true for the `machines` sort); an agent view with its own sort can
/// interleave machines, and a header per run would then repeat a machine.
fn list_entries(
    rows: Vec<EndpointAgentRow>,
    headers: bool,
    opened_streams: Option<&HashSet<String>>,
) -> Vec<ListEntry> {
    // A view asks for stream lines or machine headers, never both.
    if opened_streams.is_some() {
        return stream_groups::fold(rows, opened_streams, |row| (&row.agent, row.stale))
            .into_iter()
            .map(|entry| match entry {
                StreamEntry::Line(line) => ListEntry::Stream(line),
                StreamEntry::Agent(row) => ListEntry::Agent(row),
            })
            .collect();
    }
    let headers = headers && endpoints_are_contiguous(rows.iter().map(|row| &row.endpoint_id));
    let mut entries = Vec::with_capacity(rows.len());
    let mut previous: Option<ClientEndpointId> = None;
    for row in rows {
        if headers && previous.as_ref() != Some(&row.endpoint_id) {
            previous = Some(row.endpoint_id.clone());
            entries.push(ListEntry::Header {
                label: row.machine_label.clone(),
                stale: row.stale,
            });
        }
        entries.push(ListEntry::Agent(row));
    }
    entries
}

fn endpoints_are_contiguous<'a>(ids: impl Iterator<Item = &'a ClientEndpointId>) -> bool {
    let mut seen: Vec<&ClientEndpointId> = Vec::new();
    for id in ids {
        match seen.last() {
            Some(last) if *last == id => {}
            _ if seen.contains(&id) => return false,
            _ => seen.push(id),
        }
    }
    true
}

struct EndpointAgentRow {
    endpoint_id: ClientEndpointId,
    machine_label: String,
    stale: bool,
    agent: super::agent_sidebar::AgentRow,
}

/// Apply `color_rows_by_machine`. Stale rows are repainted afterwards by the
/// stale style, so they need no case here.
fn color_by_machine(
    rows: &mut [Vec<crate::ui::ResolvedToken>],
    config: &ClientShellConfig,
    label: &str,
) {
    use crate::ui::ResolvedTokenKind as Kind;

    if !config.agents.color_rows_by_machine {
        return;
    }
    let Some(fg) = config
        .agents
        .machine_header
        .as_ref()
        .and_then(|token| token.style_for_value(label))
        .and_then(|style| style.fg)
    else {
        return;
    };
    for token in rows.iter_mut().flatten() {
        if !matches!(
            token.kind,
            Kind::StateIcon | Kind::StateText(_) | Kind::GitStatus { .. }
        ) {
            token.style.fg.get_or_insert(fg);
        }
    }
}

fn agent_rows(
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &ClientShellConfig,
    grouped_by_stream: bool,
) -> Vec<EndpointAgentRow> {
    let mut rendered_rows = endpoints
        .iter()
        .filter_map(|endpoint| {
            endpoint.snapshot.as_deref().map(|snapshot| {
                snapshot
                    .agents
                    .iter()
                    .filter_map(|agent| {
                        super::agent_sidebar::agent_row(
                            snapshot,
                            &agent.pane_id,
                            config,
                            (endpoints.len() > 1 || config.client_agent_view().is_none())
                                .then_some(endpoint.label.as_str()),
                            grouped_by_stream,
                        )
                    })
                    .map(|mut agent| {
                        color_by_machine(&mut agent.rows, config, &endpoint.label);
                        agent
                    })
                    .map(|agent| ((endpoint.endpoint_id.clone(), agent.pane_id.clone()), agent))
                    .collect::<Vec<_>>()
            })
        })
        .flatten()
        .collect::<HashMap<_, _>>();

    super::aggregate_navigation::aggregate_agent_rows(endpoints, active_endpoint_id, config)
        .into_iter()
        .filter_map(|row| {
            let key = (row.endpoint.endpoint_id.clone(), row.agent.pane_id.clone());
            let mut agent = rendered_rows.remove(&key)?;
            agent.focused &= row.endpoint.endpoint_id == active_endpoint_id;
            Some(EndpointAgentRow {
                endpoint_id: row.endpoint.endpoint_id.clone(),
                machine_label: row.endpoint.label.to_owned(),
                stale: row.endpoint.stale(),
                agent,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ssh(id: &str) -> ClientEndpointId {
        ClientEndpointId::Ssh(crate::client::endpoint::ProfileId::parse(id).unwrap())
    }

    #[test]
    fn endpoints_are_contiguous_accepts_one_run_per_endpoint() {
        let a = ssh("0123456789abcdef0123456789abcdef");
        let ids = [
            ClientEndpointId::Local,
            ClientEndpointId::Local,
            a.clone(),
            a,
        ];
        assert!(endpoints_are_contiguous(ids.iter()));
        assert!(endpoints_are_contiguous([].iter()));
    }

    #[test]
    fn endpoints_are_contiguous_rejects_an_interleaved_endpoint() {
        // An agent view with its own sort can put Local, remote, Local: a
        // header per run would then name Local twice.
        let ids = [
            ClientEndpointId::Local,
            ssh("0123456789abcdef0123456789abcdef"),
            ClientEndpointId::Local,
        ];
        assert!(!endpoints_are_contiguous(ids.iter()));
    }
}
