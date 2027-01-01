//! Per-turn repetition feedback. No total tool-call budget or hidden permission.
#[derive(Default)]
pub(super) struct Repetition {
    last: Option<(String, String)>,
    count: usize,
}
impl Repetition {
    /// Compare semantic object arguments so formatting cannot hide a repeated action.
    pub(super) fn observe(&mut self, tool: &str, arguments: &str) -> usize {
        let args = serde_json::from_str::<serde_json::Value>(arguments)
            .and_then(|v| serde_json::to_string(&v))
            .unwrap_or_else(|_| arguments.to_owned());
        let key = (tool.to_owned(), args);
        if self.last.as_ref() == Some(&key) {
            self.count += 1;
        } else {
            self.last = Some(key);
            self.count = 1;
        }
        self.count
    }
}
#[test]
fn repeated_actions_warn_then_pause_and_changed_action_resets() {
    let mut r = Repetition::default();
    assert_eq!(r.observe("run_command", r#"{"command":"git status"}"#), 1);
    assert_eq!(
        r.observe("run_command", r#"{ "command": "git status" }"#),
        2
    );
    assert_eq!(r.observe("run_command", r#"{"command":"git status"}"#), 3);
    assert_eq!(r.observe("run_command", r#"{"command":"git status"}"#), 4);
    assert_eq!(r.observe("run_command", r#"{"command":"git diff"}"#), 1);
}
