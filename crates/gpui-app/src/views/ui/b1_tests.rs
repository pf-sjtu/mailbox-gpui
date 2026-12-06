use super::{feedback::TaskProgress, scroll::scroll_destination, view_state::ListState};
use gpui_kit::px;

#[test]
fn list_error_takes_priority_over_pending_and_empty() {
    assert_eq!(ListState::from_load(false, true, true), ListState::Failed);
    assert_eq!(ListState::from_load(false, false, true), ListState::Failed);
    assert_eq!(ListState::from_load(false, true, false), ListState::Loading);
    assert_eq!(ListState::from_load(false, false, false), ListState::Empty);
    assert_eq!(ListState::from_load(true, false, true), ListState::Content);
}

#[test]
fn task_progress_needs_a_nonzero_known_total() {
    assert_eq!(TaskProgress::new(5, None).percent(), None);
    assert_eq!(TaskProgress::new(5, Some(0)).percent(), None);
    assert_eq!(TaskProgress::new(5, Some(8)).percent(), Some(62));
    assert_eq!(TaskProgress::new(u64::MAX, Some(8)).percent(), Some(100));
}

#[test]
fn keyboard_scroll_clamps_at_both_ends() {
    let offset = |key, current| scroll_destination(key, px(current), px(160.), px(100.));
    assert_eq!(offset("end", 0.), Some(px(-160.)));
    assert_eq!(offset("home", -110.), Some(px(0.)));
    assert_eq!(offset("pagedown", -120.), Some(px(-160.)));
    assert_eq!(offset("pageup", -30.), Some(px(0.)));
    assert_eq!(offset("up", -70.), Some(px(-38.)));
    assert_eq!(offset("down", -70.), Some(px(-102.)));
    assert_eq!(offset("left", -70.), None);
}
