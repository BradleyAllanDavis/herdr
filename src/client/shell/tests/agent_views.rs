//! `[[ui.sidebar.agents.views]]`: views the client owns, picked by button or key, kept on every
//! machine.

use super::machine_groups::{agent, federated, frame_lines, machines_config};
use super::*;
use crate::api::schema::{AgentStatus, AgentViewSetParams};
use crate::client::endpoint::ClientEndpointId;
use crate::config::{AgentPanelSortConfig, SidebarConfig};
use crate::input::TerminalKey;
use crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEventKind};

/// The views modules/herdr ships to the client hosts.
const VIEWS: &str = r#"
[[agents.views]]
label = "stream"
sort = [{ field = { token = "ord" } }, { field = "attention", order = "desc" }]
[[agents.views]]
label = "need"
filter = { op = "not", filter = { op = "eq", field = "status", value = "working" } }
[[agents.views]]
label = "all"
[[agents.views]]
label = "host"
sort = [{ field = { token = "machine" } }]
"#;

fn views_config(sidebar_width: u16) -> ClientShellConfig {
    let sidebar: SidebarConfig = toml::from_str(VIEWS).expect("views");
    machines_config(|config| {
        config.ui.agent_panel_sort = AgentPanelSortConfig::Priority;
        config.ui.sidebar_width = sidebar_width;
        config.ui.sidebar_max_width = 72;
        config.ui.sidebar.agents.views = sidebar.agents.views;
        config.keys.cycle_agent_view = crate::config::BindingConfig::one("alt+e");
    })
}

fn server_view(json: &str) -> AgentViewSetParams {
    serde_json::from_str(json).expect("a server's view")
}

fn two_machines(sidebar_width: u16) -> (ClientShellState, ClientEndpointId) {
    let (state, ids) = federated(
        views_config(sidebar_width),
        &[(
            "tank",
            '2',
            true,
            vec![
                agent("p1", "tank busy", AgentStatus::Working, 1),
                agent("p2", "tank waiting", AgentStatus::Blocked, 2),
            ],
        )],
        vec![agent("p1", "local busy", AgentStatus::Working, 1)],
    );
    (state, ids[0].clone())
}

fn button(state: &mut ClientShellState, view: usize) -> Rect {
    frame_lines(state);
    let hit = state.hits.agent_views.iter().find(|(_, hit)| *hit == view);
    hit.expect("view button").0
}

fn click(state: &mut ClientShellState, rect: Rect) -> ClientShellInput {
    state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: rect.x,
        row: rect.y,
        modifiers: KeyModifiers::NONE,
    })])
}

/// The agent names in the panel, top to bottom.
fn listed(state: &mut ClientShellState) -> Vec<&'static str> {
    let lines = frame_lines(state);
    let mut found = ["tank busy", "tank waiting", "local busy"]
        .into_iter()
        .filter_map(|name| {
            let row = lines.iter().position(|line| line.contains(name))?;
            Some((row, name))
        })
        .collect::<Vec<_>>();
    found.sort();
    found.into_iter().map(|(_, name)| name).collect()
}

#[test]
fn a_clicked_view_stays_when_another_machine_is_shown() {
    let (mut state, tank) = two_machines(50);
    // Each server holds its own view, as after the needs-you plugin ran on one of them.
    state.set_test_endpoint_agent_view(
        &tank,
        Some(server_view(
            r#"{"source":"plugin:bradley.needs-you","label":"by host","sort":[{"field":{"token":"machine"}}]}"#,
        )),
    );
    let need = button(&mut state, 1);
    assert!(click(&mut state, need).repaint);
    assert_eq!(listed(&mut state), ["tank waiting"]);

    assert!(state.activate_endpoint_projection(&tank));
    assert_eq!(state.config.agent_view, 1);
    assert_eq!(listed(&mut state), ["tank waiting"]);

    // A server changing its own view, as the plugin's startup hook does, changes nothing here.
    state.set_test_endpoint_agent_view(
        &tank,
        Some(server_view(
            r#"{"source":"plugin:bradley.needs-you","label":"by stream","sort":[{"field":{"token":"ord"}}]}"#,
        )),
    );
    assert_eq!(listed(&mut state), ["tank waiting"]);
    assert!(state.activate_endpoint_projection(&ClientEndpointId::Local));
    assert_eq!(listed(&mut state), ["tank waiting"]);
}

#[test]
fn buttons_sit_right_aligned_beside_the_title_and_the_key_cycles_them() {
    let (mut state, _) = two_machines(50);
    let lines = frame_lines(&mut state);
    let first = button(&mut state, 0);
    let header = &lines[usize::from(first.y)];
    assert!(header.contains("agents"), "{header}");
    assert!(header.contains(" stream  need  all  host "), "{header}");
    assert!(!header.contains("priority"), "{header}");
    // The last button ends at the panel's edge, before the separator.
    assert_eq!(button(&mut state, 3).right(), 49);
    assert!(state.hits.agent_sort_toggle.is_empty());

    let press = |state: &mut ClientShellState| {
        state.handle_raw_events(vec![RawInputEvent::Key(TerminalKey::new(
            KeyCode::Char('e'),
            KeyModifiers::ALT,
        ))])
    };
    for expected in [1, 2, 3, 0] {
        assert!(press(&mut state).repaint);
        assert_eq!(state.config.agent_view, expected);
    }
}

#[test]
fn narrow_panels_shorten_the_buttons_without_covering_the_title() {
    let header = |sidebar_width| {
        let (mut state, _) = two_machines(sidebar_width);
        state.config.sidebar_min_width = 8;
        state.sidebar_width = sidebar_width;
        let lines = frame_lines(&mut state);
        let row = usize::from(state.hits.agent_body.y - 2);
        let text = lines[row]
            .chars()
            .take(usize::from(sidebar_width) - 1)
            .collect::<String>();
        (text, state.hits.agent_views.clone())
    };
    let (initials, hits) = header(24);
    assert!(initials.starts_with(" agents"), "{initials}");
    assert!(initials.ends_with(" s  n  a  h "), "{initials}");
    assert_eq!(hits.len(), 4);
    // Only the chosen view: a click on it moves to the next one.
    let (one, hits) = header(18);
    assert!(
        one.starts_with(" agents ") && one.ends_with(" stream "),
        "{one}"
    );
    assert_eq!(hits.iter().map(|(_, view)| *view).collect::<Vec<_>>(), [1]);
    let (none, hits) = header(12);
    assert!(
        none.starts_with(" agents") && !none.contains("stream"),
        "{none}"
    );
    assert!(hits.is_empty());
}

#[test]
fn the_chosen_view_is_remembered_and_a_lone_server_follows_it() {
    let path = std::env::temp_dir().join(format!(
        "herdr-agent-view-preferences-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let start = || {
        let mut state = ClientShellState::new(views_config(50).with_preferences_path(path.clone()));
        let mut local = snapshot();
        local.agents = vec![
            agent("pane_1", "local busy", AgentStatus::Working, 1),
            agent("pane_2", "tank waiting", AgentStatus::Blocked, 2),
        ];
        // The server's own view orders the busy agent only.
        local.agent_view_label = Some("by stream".into());
        local.agent_order = vec!["pane_1".into()];
        state.set_snapshot(Box::new(local));
        state.set_pane_surface(surface());
        state
    };
    let mut state = start();
    let need = button(&mut state, 1);
    click(&mut state, need);
    assert_eq!(listed(&mut state), ["tank waiting"]);
    // Keyboard navigation walks the same list.
    let snapshot = state.snapshot.as_deref().expect("snapshot");
    assert_eq!(
        super::super::aggregate_navigation::single_agent_pane_ids(
            &state.endpoints,
            snapshot,
            &state.config
        ),
        ["pane_2"]
    );
    state.sidebar_collapsed = true;
    state.compose(100, 28).expect("collapsed");
    assert_eq!(state.hits.agents.len(), 1);

    assert_eq!(start().config.agent_view, 1);
    std::fs::remove_file(path).expect("remove preferences");
}

#[test]
fn a_reload_that_reorders_the_views_keeps_the_chosen_one() {
    let mut config = views_config(50);
    config.agent_view = 1;
    let mut reloaded = Config::default();
    reloaded.ui.sidebar.agents.views = config.agents.views.iter().rev().cloned().collect();
    config.apply_live_config(&reloaded, &[], &[]);
    assert_eq!(
        config
            .client_agent_view()
            .and_then(|view| view.label.as_deref()),
        Some("need")
    );
}
