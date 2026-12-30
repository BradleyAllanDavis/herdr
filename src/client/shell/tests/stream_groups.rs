//! A view sorted by the token `ord`: one folded line per `stream`, opened by a click.

use super::machine_groups::{agent, federated, frame_lines, line_index, machines_config};
use super::*;
use crate::api::schema::AgentStatus;
use crate::client::endpoint::ClientEndpointId;
use crate::config::{AgentPanelSortConfig, AgentSidebarToken};
use crossterm::event::{KeyModifiers, MouseButton, MouseEventKind};

fn pane(
    id: &str,
    name: &str,
    status: AgentStatus,
    stream: &str,
    ord: &str,
    need: Option<&str>,
) -> ClientShellAgent {
    let mut agent = agent(id, name, status, 1);
    agent.tokens = vec![("stream".into(), stream.into()), ("ord".into(), ord.into())];
    if let Some(need) = need {
        agent.tokens.push(("need".into(), need.into()));
    }
    agent
}

fn by_stream_view() -> crate::api::schema::AgentViewSetParams {
    serde_json::from_str(
        r#"{"source":"plugin:bradley.needs-you","label":"by stream","sort":[{"field":{"token":"ord"}},{"field":"attention","order":"desc"}]}"#,
    )
    .expect("the view the needs-you plugin sends")
}

fn click(state: &mut ClientShellState, needle: &str) -> ClientShellInput {
    let lines = frame_lines(state);
    let row = line_index(&lines, needle);
    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 6,
        row: row as u16,
        modifiers: KeyModifiers::empty(),
    })])
}

fn shown(state: &mut ClientShellState, needle: &str) -> bool {
    frame_lines(state).iter().any(|line| line.contains(needle))
}

#[test]
fn streams_fold_to_one_line_each_and_open_on_click() {
    let (mut state, _) = federated(
        machines_config(|config| {
            config.ui.agent_panel_sort = AgentPanelSortConfig::Priority;
            config.ui.sidebar_width = 40;
            // As modules/herdr configures it: the need line is a second row.
            config.ui.sidebar.agents.rows = vec![
                vec![AgentSidebarToken::Agent],
                vec![AgentSidebarToken::Custom("need".into())],
            ];
        }),
        &[(
            "tank",
            '2',
            true,
            vec![
                pane(
                    "p1",
                    "tank money",
                    AgentStatus::Blocked,
                    "money",
                    "0:money:0",
                    Some("answer: btc"),
                ),
                pane(
                    "p2",
                    "tank infra",
                    AgentStatus::Working,
                    "infra",
                    "3:infra:3",
                    Some("running"),
                ),
            ],
        )],
        vec![
            pane(
                "p1",
                "local money",
                AgentStatus::Idle,
                "money",
                "0:money:4",
                None,
            ),
            // Not yet labelled by the resolver.
            agent("p2", "local stray", AgentStatus::Idle, 1),
        ],
    );
    state.set_test_endpoint_agent_view(&ClientEndpointId::Local, Some(by_stream_view()));

    let lines = frame_lines(&mut state);
    let money = line_index(&lines, "▸ ● money (2) answer: btc");
    let infra = line_index(&lines, "▸ ● infra (1)");
    let other = line_index(&lines, "▸ ○ other (1)");
    assert_eq!([infra, other], [money + 1, money + 2]);
    assert!(!lines[infra].contains("running"), "{}", lines[infra]);
    for name in ["tank money", "local money", "tank infra", "local stray"] {
        assert!(!shown(&mut state, name), "{name} should be folded");
    }

    // A folded target scrolls to its stream line, the second entry.
    let tank = state.endpoints[1].endpoint_id.clone();
    state.reveal_endpoint_agent(&tank, "p2", 1);
    assert_eq!(state.agent_scroll, 1);
    state.agent_scroll = 0;

    assert!(click(&mut state, "money (2)").repaint);
    let lines = frame_lines(&mut state);
    let money = line_index(&lines, "▾ ● money (2)");
    let blocked = line_index(&lines, "tank money");
    let idle = line_index(&lines, "local money");
    assert_eq!(blocked, money + 1);
    // The blocked row keeps its own need line; its stream label is not repeated.
    assert!(
        lines[blocked + 1].contains("answer: btc"),
        "{}",
        lines[blocked + 1]
    );
    assert_eq!(idle, blocked + 2);
    assert!(!lines[blocked].contains("money ·"), "{}", lines[blocked]);
    assert!(!shown(&mut state, "tank infra"));

    // Agent rows under a stream line are still click targets.
    let activated = click(&mut state, "local money");
    assert!(!activated.actions.is_empty() || !activated.requests.is_empty());

    click(&mut state, "money (2)");
    assert!(!shown(&mut state, "local money"));
}

#[test]
fn one_machine_folds_too() {
    let (mut state, _) = federated(
        machines_config(|config| {
            config.ui.agent_panel_sort = AgentPanelSortConfig::Priority;
        }),
        &[],
        vec![
            pane("p1", "first", AgentStatus::Working, "gtd", "3:gtd", None),
            pane("p2", "second", AgentStatus::Idle, "gtd", "3:gtd:4", None),
        ],
    );
    let mut local = state.endpoints[0].snapshot.as_deref().unwrap().clone();
    local.agent_view_label = Some("by stream".into());
    local.agent_order = vec!["p1".into(), "p2".into()];
    state.set_snapshot(Box::new(local));
    state.set_test_endpoint_agent_view(&ClientEndpointId::Local, Some(by_stream_view()));

    assert!(shown(&mut state, "▸ ● gtd (2)"));
    assert!(!shown(&mut state, "second"));
    assert!(click(&mut state, "gtd (2)").repaint);
    assert!(shown(&mut state, "first") && shown(&mut state, "second"));
}

#[test]
fn no_stream_tokens_means_a_flat_list() {
    let (mut state, _) = federated(
        machines_config(|config| {
            config.ui.agent_panel_sort = AgentPanelSortConfig::Priority;
        }),
        &[(
            "tank",
            '2',
            true,
            vec![agent("p1", "tank agent", AgentStatus::Idle, 1)],
        )],
        vec![agent("p1", "local agent", AgentStatus::Idle, 1)],
    );
    state.set_test_endpoint_agent_view(&ClientEndpointId::Local, Some(by_stream_view()));

    assert!(shown(&mut state, "local agent") && shown(&mut state, "tank agent"));
    assert!(!shown(&mut state, "other ("));
}

#[test]
fn without_a_mouse_the_list_stays_flat() {
    let (mut state, _) = federated(
        machines_config(|config| {
            config.ui.agent_panel_sort = AgentPanelSortConfig::Priority;
            config.ui.mouse_capture = false;
        }),
        &[],
        vec![pane("p1", "only", AgentStatus::Idle, "gtd", "4:gtd", None)],
    );
    state.set_test_endpoint_agent_view(&ClientEndpointId::Local, Some(by_stream_view()));

    assert!(!shown(&mut state, "▸"));
}
