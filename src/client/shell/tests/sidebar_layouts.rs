//! `[[ui.sidebar.layouts]]`: spaces and agents in a left and/or right column, cycled by a key.

use super::machine_groups::agent;
use super::*;
use crate::api::schema::AgentStatus;
use crate::input::TerminalKey;
use crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEventKind};

/// The three layouts modules/herdr ships to the client hosts.
fn layouts_config() -> Config {
    toml::from_str(
        r#"
[keys]
cycle_sidebar_layout = "prefix+shift+b"

[[ui.sidebar.layouts]]
name = "today"
left = ["spaces", "agents"]

[[ui.sidebar.layouts]]
name = "agents-right"
left = ["spaces"]
right = ["agents"]
right_width = 40

[[ui.sidebar.layouts]]
name = "right-only"
left = []
right = ["spaces", "agents"]
right_width = 44
"#,
    )
    .expect("layouts config")
}

fn state_in_layout(layout: usize) -> ClientShellState {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&layouts_config()));
    state.config.sidebar_layout = layout;
    let mut snapshot = snapshot();
    snapshot.agents = vec![agent("pane_1", "reviewer", AgentStatus::Idle, 1)];
    state.set_snapshot(Box::new(snapshot));
    state.set_pane_surface(surface());
    state.compose(165, 30).expect("composed");
    state
}

fn mouse(state: &mut ClientShellState, kind: MouseEventKind, at: (u16, u16)) -> ClientShellInput {
    state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
        kind,
        column: at.0,
        row: at.1,
        modifiers: KeyModifiers::NONE,
    })])
}

fn columns(state: &ClientShellState, cols: u16) -> (u16, u16, u16) {
    let layout = state.layout(cols, 30);
    assert_eq!(layout.pane_surface.x, layout.sidebar.width);
    assert_eq!(
        layout.pane_surface.right(),
        cols - layout.sidebar_right.width
    );
    assert_eq!(layout.sidebar_right.right(), cols);
    (
        layout.sidebar.width,
        layout.pane_surface.width,
        layout.sidebar_right.width,
    )
}

#[test]
fn each_layout_carves_its_columns_out_of_the_terminal() {
    let mut state = state_in_layout(0);
    let left = state.sidebar_width;
    assert_eq!(columns(&state, 165), (left, 165 - left, 0));
    state.config.sidebar_layout = 1;
    assert_eq!(columns(&state, 165), (left, 165 - left - 40, 40));
    assert_eq!(columns(&state, 237), (left, 237 - left - 40, 40));
    // Collapsing shrinks the left column only.
    state.sidebar_collapsed = true;
    assert_eq!(columns(&state, 165), (4, 121, 40));
    state.config.sidebar_layout = 2;
    assert_eq!(columns(&state, 165), (0, 121, 44));
    // A terminal too narrow for both keeps one pane column.
    state.sidebar_collapsed = false;
    state.config.mobile_width_threshold = 0;
    state.config.sidebar_layout = 1;
    assert_eq!(columns(&state, left + 10), (left, 1, 9));
}

#[test]
fn a_single_left_layout_draws_the_same_frame_as_no_layouts() {
    let frame = |config: &Config| {
        let mut state = ClientShellState::new(ClientShellConfig::from_config(config));
        state.set_snapshot(Box::new(snapshot()));
        state.set_pane_surface(surface());
        assert!(state.layout(165, 30).sidebar_right.is_empty());
        state.compose(165, 30).expect("composed").frame
    };
    assert_eq!(
        frame_rows(&frame(&Config::default())),
        frame_rows(&frame(&layouts_config()))
    );
}

#[test]
fn right_column_takes_clicks_and_section_drags() {
    let mut state = state_in_layout(2);
    let column = state.layout(165, 30).sidebar_right;
    for hit in [
        state.hits.workspaces[0].rect,
        state.hits.agents[0].0,
        state.hits.new_workspace,
        state.hits.global_launcher,
        state.hits.sidebar_section_divider,
    ] {
        assert!(!hit.is_empty() && hit.x > column.x, "{hit:?} in {column:?}");
    }
    assert!(state.hits.sidebar_divider.is_empty());
    assert!(state.hits.sidebar_toggle.is_empty());

    let divider = state.hits.sidebar_section_divider;
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Left),
        (divider.x, divider.y),
    );
    mouse(
        &mut state,
        MouseEventKind::Drag(MouseButton::Left),
        (divider.x, 20),
    );
    mouse(
        &mut state,
        MouseEventKind::Up(MouseButton::Left),
        (divider.x, 20),
    );
    assert!((state.sidebar_section_split - 20.0 / 30.0).abs() < 0.01);

    state.compose(165, 30).expect("composed");
    let menu = state.hits.global_launcher;
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Left),
        (menu.x, menu.y),
    );
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::GlobalMenu(_))
    ));
}

#[test]
fn menu_stays_clear_of_the_collapse_button_when_spaces_fill_the_left_column() {
    let mut state = state_in_layout(1);
    let toggle = state.hits.sidebar_toggle;
    let menu = state.hits.global_launcher;
    assert_eq!(menu.y, toggle.y);
    assert!(menu.right() <= toggle.x, "{menu:?} {toggle:?}");
    let frame = state.compose(165, 30).expect("composed").frame;
    assert!(frame_rows(&frame)[usize::from(toggle.y)].contains("menu«"));
    // Spaces alone leave no divider to drag; the agents sit in the right column.
    assert!(state.hits.sidebar_section_divider.is_empty());
    assert!(state.hits.agents[0].0.x > state.layout(165, 30).sidebar_right.x);
}

#[test]
fn a_collapsed_left_column_leaves_the_right_column_open() {
    let mut state = state_in_layout(1);
    state.sidebar_collapsed = true;
    state.compose(165, 30).expect("composed");
    let right = state.layout(165, 30).sidebar_right;
    assert_eq!(right.width, 40);
    assert!(state.hits.agents.iter().any(|(rect, _)| rect.x > right.x));
    assert!(!state.hits.sidebar_toggle.is_empty());
}

#[test]
fn the_bound_key_cycles_layouts_and_resizes_the_panes() {
    let mut state = state_in_layout(0);
    let press = |state: &mut ClientShellState| {
        state.handle_raw_events(vec![
            RawInputEvent::Key(TerminalKey::new(KeyCode::Char('b'), KeyModifiers::CONTROL)),
            RawInputEvent::Key(TerminalKey::new(KeyCode::Char('b'), KeyModifiers::SHIFT)),
        ])
    };
    for expected in [1, 2, 0] {
        let outcome = press(&mut state);
        assert!(outcome.resize && outcome.repaint);
        assert_eq!(state.config.sidebar_layout, expected);
    }
    // Without a second layout the key does nothing.
    state.config.sidebar_layouts.clear();
    assert!(!press(&mut state).resize);
}

#[test]
fn the_unavailable_screen_shows_the_machine_list_when_no_column_would() {
    // Right-only layout on a phone-width terminal, before any machine has answered.
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&layouts_config()));
    state.config.sidebar_layout = 2;
    let frame = state.compose(40, 20).expect("unavailable screen");
    let text = frame
        .cells
        .iter()
        .map(|cell| cell.symbol.as_str())
        .collect::<String>();
    assert!(text.contains("machines"), "{text}");
    assert_eq!(state.config.sidebar_layouts.len(), 3);
    assert_eq!(state.config.sidebar_layout, 2);
}

#[test]
fn a_collapsed_strip_offers_no_drop_slot_for_the_right_column_list() {
    let mut state = state_in_layout(2);
    let mut many = snapshot();
    for index in 2..=5 {
        let mut workspace = many.workspaces[0].clone();
        workspace.workspace_id = format!("ws_{index}");
        workspace.focused = false;
        many.workspaces.push(workspace);
    }
    state.set_snapshot(Box::new(many));
    state.config.sidebar_layouts[2].left = vec![crate::config::SidebarComponent::Agents];
    state.config.sidebar_layouts[2].right = vec![crate::config::SidebarComponent::Spaces];
    state.sidebar_collapsed = true;
    state.compose(165, 30).expect("composed");
    let right = state.hits.workspace_body;
    assert!(right.x > 100, "{right:?}");
    assert!(state.hits.workspaces.iter().any(|hit| hit.rect.x < right.x));
    let listed = state
        .hits
        .workspaces
        .iter()
        .filter(|hit| hit.rect.x >= right.x)
        .map(|hit| (hit.workspace_id.clone(), hit.rect))
        .collect::<Vec<_>>();
    let (dragged, first) = listed[0].clone();
    // Just above the second entry, a row where the strip's numbered list has a slot too.
    let (before, second) = listed[1].clone();
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Left),
        (first.x + 2, first.y),
    );
    mouse(
        &mut state,
        MouseEventKind::Drag(MouseButton::Left),
        (second.x + 2, second.y - 1),
    );
    let Some(ClientChromeDrag::Workspace { target, .. }) = &state.chrome_drag else {
        panic!("no drag for {dragged}");
    };
    assert_eq!(
        target.as_ref().and_then(|(id, _)| id.as_ref()),
        Some(&before)
    );
}
