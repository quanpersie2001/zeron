use std::borrow::Borrow;

use crate::{MessagePart, MessageRole, MessageStatus, SessionMessageEntry, TurnOutcome};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    /// The user message that opened it, when one is known.
    pub opened_by: Option<String>,
    /// `None` while it runs.
    pub outcome: Option<TurnOutcome>,
    /// Indexes into the entries given, both inclusive.
    pub start: usize,
    pub end: usize,
    /// The last entry's id as a joined transcript shows it (a continuation's root).
    pub last_id: String,
}

pub fn turns<E: Borrow<SessionMessageEntry>>(entries: &[E], running: Option<&str>) -> Vec<Turn> {
    let entries: Vec<&SessionMessageEntry> = entries.iter().map(Borrow::borrow).collect();
    let first_mark = entries.iter().position(|entry| entry.turn.is_some());
    let after_last_mark = entries.iter().rposition(|entry| entry.turn.is_some()).map_or(0, |i| i + 1);
    let running_start = running.and_then(|id| {
        entries.iter().position(|entry| entry.id == id).map(|i| i.max(after_last_mark))
    });
    let marked_start = first_mark.map(|end| {
        let mark = entries[end].turn.as_ref().unwrap();
        entries.iter().position(|entry| entry.id == mark.opened_by).unwrap_or(end).min(end)
    });
    let inferred_end = marked_start.unwrap_or(entries.len()).min(running_start.unwrap_or(entries.len()));
    let last_id = |end: usize| {
        entries[end].continuation_of.as_ref().unwrap_or(&entries[end].id).clone()
    };
    let mut out = Vec::new();
    let mut next = 0;
    let mut i = 0;
    while i < inferred_end {
        let root = entries[i];
        if root.role != MessageRole::Assistant {
            i += 1;
            continue;
        }
        let mut end = i;
        while end + 1 < entries.len() && entries[end + 1].continuation_of.as_deref() == Some(root.id.as_str()) {
            end += 1;
        }
        let following = entries[end + 1..].iter().find(|entry| entry.role != MessageRole::System);
        let boundary = following.is_none_or(|entry| entry.role == MessageRole::User);
        let group = &entries[i..=end];
        let outcome = if group.iter().any(|entry| entry.status == Some(MessageStatus::Aborted)) {
            Some(TurnOutcome::Interrupted)
        } else if group.iter().any(|entry| entry.parts.iter().any(|part| matches!(part, MessagePart::Error { .. }))) {
            Some(TurnOutcome::Errored)
        } else if group.iter().all(|entry| entry.status == Some(MessageStatus::Complete)) {
            Some(TurnOutcome::Completed)
        } else {
            None
        };
        if end < inferred_end && boundary && outcome.is_some() {
            let opener = (next..=end).find(|&at| entries[at].role == MessageRole::User);
            out.push(Turn {
                opened_by: opener.map(|at| entries[at].id.clone()),
                outcome,
                start: opener.unwrap_or(next),
                end,
                last_id: last_id(end),
            });
            next = end + 1;
        }
        i = end + 1;
    }
    for (end, entry) in entries.iter().enumerate() {
        let Some(mark) = &entry.turn else { continue };
        let start = entries.iter().position(|entry| entry.id == mark.opened_by).unwrap_or(next).max(next);
        out.push(Turn {
            opened_by: Some(mark.opened_by.clone()),
            outcome: Some(mark.outcome),
            start,
            end,
            last_id: last_id(end),
        });
        next = end + 1;
    }
    if let Some(start) = running_start.filter(|&start| start < entries.len()) {
        let end = entries.len() - 1;
        out.push(Turn {
            opened_by: running.map(str::to_owned),
            outcome: None,
            start,
            end,
            last_id: last_id(end),
        });
    }
    out
}

/// The unsettled turn left at the end: (opener id, last entry id), for crash recovery.
pub fn unsettled_turn<E: Borrow<SessionMessageEntry>>(
    entries: &[E],
    opened_by: Option<&str>,
) -> Option<(String, String)> {
    let entries: Vec<&SessionMessageEntry> = entries.iter().map(Borrow::borrow).collect();
    let tail = entries.iter().rfind(|entry| entry.role != MessageRole::System)?;
    if tail.turn.is_some() {
        return None;
    }
    let opener = opened_by.and_then(|id| entries.iter().position(|entry| {
        entry.id == id && entry.role == MessageRole::User
    })).or_else(|| match entries.iter().rposition(|entry| entry.turn.is_some()) {
        Some(last) => (last + 1..entries.len()).find(|&i| entries[i].role == MessageRole::User),
        None => entries.iter().rposition(|entry| entry.role == MessageRole::User),
    })?;
    Some((entries[opener].id.clone(), tail.id.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TurnMark;

    fn entry(id: &str, role: MessageRole) -> SessionMessageEntry {
        SessionMessageEntry {
            id: id.into(),
            role,
            parts: Vec::new(),
            created_at: 0,
            device_id: "d".into(),
            status: Some(MessageStatus::Complete),
            continuation_of: None,
            duration_ms: None,
            turn: None,
            context_omitted: None,
        }
    }

    fn user(id: &str) -> SessionMessageEntry { entry(id, MessageRole::User) }
    fn assistant(id: &str) -> SessionMessageEntry { entry(id, MessageRole::Assistant) }
    fn marked(mut entry: SessionMessageEntry, opener: &str, outcome: TurnOutcome) -> SessionMessageEntry {
        entry.turn = Some(TurnMark { opened_by: opener.into(), outcome });
        entry
    }
    fn turn(opener: Option<&str>, outcome: Option<TurnOutcome>, start: usize, end: usize, last: &str) -> Turn {
        Turn { opened_by: opener.map(str::to_owned), outcome, start, end, last_id: last.into() }
    }

    #[test]
    fn marks_bound_turns() {
        use TurnOutcome::*;
        let entries = vec![
            marked(user("u1"), "u1", Completed),
            user("u2"), marked(assistant("a2"), "u2", Errored),
            marked(user("u3"), "u3", Interrupted),
        ];
        assert_eq!(turns(&entries, None), vec![
            turn(Some("u1"), Some(Completed), 0, 0, "u1"),
            turn(Some("u2"), Some(Errored), 1, 2, "a2"),
            turn(Some("u3"), Some(Interrupted), 3, 3, "u3"),
        ]);
        let entries = vec![marked(assistant("a"), "missing", Completed)];
        assert_eq!(turns(&entries, None), vec![turn(Some("missing"), Some(Completed), 0, 0, "a")]);
    }

    #[test]
    fn a_steer_stays_inside_its_turn() {
        let entries = vec![
            marked(user("before"), "before", TurnOutcome::Completed),
            user("u1"), assistant("a1"), user("u2"),
            marked(assistant("a2"), "u1", TurnOutcome::Completed),
        ];
        assert_eq!(turns(&entries, None), vec![
            turn(Some("before"), Some(TurnOutcome::Completed), 0, 0, "before"),
            turn(Some("u1"), Some(TurnOutcome::Completed), 1, 4, "a2"),
        ]);
    }

    #[test]
    fn the_first_marked_turn_keeps_its_steer() {
        let entries = vec![
            user("u0"), assistant("a0"),
            user("u1"), assistant("a1"), user("u2"),
            marked(assistant("a2"), "u1", TurnOutcome::Completed),
        ];
        assert_eq!(turns(&entries, None), vec![
            turn(Some("u0"), Some(TurnOutcome::Completed), 0, 1, "a0"),
            turn(Some("u1"), Some(TurnOutcome::Completed), 2, 5, "a2"),
        ]);
    }

    #[test]
    fn a_recovered_turn_has_two_marks() {
        let entries = vec![user("u1"), marked(assistant("a1"), "u1", TurnOutcome::Interrupted), marked(assistant("a2"), "u1", TurnOutcome::Completed)];
        assert_eq!(turns(&entries, None), vec![
            turn(Some("u1"), Some(TurnOutcome::Interrupted), 0, 1, "a1"),
            turn(Some("u1"), Some(TurnOutcome::Completed), 2, 2, "a2"),
        ]);
    }

    #[test]
    fn old_entries_are_read_carefully() {
        use TurnOutcome::*;
        for (status, error, expected) in [
            (Some(MessageStatus::Complete), false, Some(Completed)),
            (Some(MessageStatus::Aborted), true, Some(Interrupted)),
            (Some(MessageStatus::Complete), true, Some(Errored)),
            (Some(MessageStatus::Streaming), false, None),
            (None, false, None),
        ] {
            let mut reply = assistant("a");
            reply.status = status;
            if error { reply.parts.push(MessagePart::Error { id: "e".into(), message: "failed".into() }); }
            let entries = vec![user("u"), reply];
            let expected = expected.map(|outcome| vec![turn(Some("u"), Some(outcome), 0, 1, "a")]).unwrap_or_default();
            assert_eq!(turns(&entries, None), expected);
        }
        let entries = vec![user("u"), assistant("a1"), assistant("a2"), entry("s", MessageRole::System), user("u2")];
        assert_eq!(turns(&entries, None), vec![turn(Some("u"), Some(Completed), 0, 2, "a2")]);
        let entries = vec![user("u"), assistant("a"), entry("s", MessageRole::System)];
        assert_eq!(turns(&entries, None), vec![turn(Some("u"), Some(Completed), 0, 1, "a")]);
        let mut continuation = assistant("c");
        continuation.continuation_of = Some("a".into());
        continuation.status = Some(MessageStatus::Aborted);
        let entries = vec![user("u"), assistant("a"), continuation];
        assert_eq!(turns(&entries, None), vec![turn(Some("u"), Some(Interrupted), 0, 2, "a")]);
        assert_eq!(turns(&[assistant("a")], None), vec![turn(None, Some(Completed), 0, 0, "a")]);
    }

    #[test]
    fn only_entries_before_the_first_mark_are_inferred() {
        let entries = vec![user("old"), assistant("legacy"), user("u"), marked(assistant("a"), "u", TurnOutcome::Completed), user("next"), assistant("unmarked")];
        let expected = vec![
            turn(Some("old"), Some(TurnOutcome::Completed), 0, 1, "legacy"),
            turn(Some("u"), Some(TurnOutcome::Completed), 2, 3, "a"),
        ];
        assert_eq!(turns(&entries, None), expected);
        assert_eq!(turns(&entries, Some("absent")), expected);
    }

    #[test]
    fn the_running_turn_has_no_boundary() {
        let entries = vec![user("old"), assistant("legacy"), user("u"), assistant("a1"), user("steer"), assistant("a2")];
        assert_eq!(turns(&entries, Some("u")), vec![
            turn(Some("old"), Some(TurnOutcome::Completed), 0, 1, "legacy"),
            turn(Some("u"), None, 2, 5, "a2"),
        ]);
        let entries = vec![user("u"), marked(assistant("a"), "u", TurnOutcome::Interrupted), assistant("recovery")];
        assert_eq!(turns(&entries, Some("u")), vec![
            turn(Some("u"), Some(TurnOutcome::Interrupted), 0, 1, "a"),
            turn(Some("u"), None, 2, 2, "recovery"),
        ]);
        assert_eq!(turns(&entries[..2], Some("u")), vec![turn(Some("u"), Some(TurnOutcome::Interrupted), 0, 1, "a")]);
    }

    #[test]
    fn a_durable_opener_only_overrides_an_unmarked_tail() {
        let mut entries = vec![user("u1"), assistant("a1"), user("u2"), assistant("a2")];
        assert_eq!(unsettled_turn(&entries, Some("u1")), Some(("u1".into(), "a2".into())));
        assert_eq!(unsettled_turn(&entries, Some("missing")), Some(("u2".into(), "a2".into())));
        assert_eq!(unsettled_turn(&entries, Some("a1")), Some(("u2".into(), "a2".into())));
        entries[1].turn = Some(TurnMark { opened_by: "u1".into(), outcome: TurnOutcome::Completed });
        assert_eq!(unsettled_turn(&entries, Some("u1")), Some(("u1".into(), "a2".into())));
    }

    #[test]
    fn a_durable_opener_can_precede_the_last_mark_but_not_reopen_a_marked_tail() {
        let mut entries = vec![
            user("u1"), user("u2"),
            marked(assistant("a1"), "u1", TurnOutcome::Completed), assistant("a2"),
            entry("s", MessageRole::System),
        ];
        assert_eq!(unsettled_turn(&entries, Some("u2")), Some(("u2".into(), "a2".into())));
        assert_eq!(unsettled_turn(&entries, Some("u1")), Some(("u1".into(), "a2".into())));
        assert_eq!(unsettled_turn(&entries, None), None);
        entries[3].turn = Some(TurnMark { opened_by: "u2".into(), outcome: TurnOutcome::Interrupted });
        assert_eq!(unsettled_turn(&entries, Some("u2")), None);
    }

    #[test]
    fn unsettled_turn_finds_the_opener() {
        let mut entries = vec![user("u1"), assistant("a1"), user("u2"), assistant("a2"), entry("s", MessageRole::System)];
        assert_eq!(unsettled_turn(&entries, None), Some(("u2".into(), "a2".into())));
        entries[1].turn = Some(TurnMark { opened_by: "u1".into(), outcome: TurnOutcome::Completed });
        entries.insert(4, user("steer"));
        assert_eq!(unsettled_turn(&entries, None), Some(("u2".into(), "steer".into())));
        entries[4].turn = Some(TurnMark { opened_by: "u2".into(), outcome: TurnOutcome::Interrupted });
        assert_eq!(unsettled_turn(&entries, None), None);
        assert_eq!(unsettled_turn(&[user("alone")], None), Some(("alone".into(), "alone".into())));
        assert_eq!(unsettled_turn(&[assistant("a")], None), None);
    }
}
