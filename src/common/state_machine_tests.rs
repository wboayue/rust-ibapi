use super::*;

#[test]
fn spec_gap_message_names_machine_state_and_event() {
    assert_eq!(
        spec_gap_message("link state", &"Up", &"notice 1102 \"restored\""),
        "spec gap: link state: state Up, event notice 1102 \"restored\""
    );
}
