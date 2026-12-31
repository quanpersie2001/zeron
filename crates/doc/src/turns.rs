use std::borrow::Borrow;

use crate::{MessagePart, MessageRole, MessageStatus, SessionMessageEntry, TurnOutcome};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    /// The user message that opened it, when one is known.
    pub opened_by: Option<String>,
    /// `None` while it runs.
    pub outcome: Option<TurnOutcome>,
    /// Indexes into the entries given, both inclusive. A queued opener marked
    /// without output can physically precede the previous turn's end.
    pub start: usize,
    pub end: usize,
    /// The last entry's id as a joined transcript shows it (a continuation's root).
    pub last_id: String,
}

/// The legacy prefix ends at the earliest opener referenced by any durable mark.
/// A queued user can be marked before an older turn's physically later reply.
pub fn marked_turn_start<E: Borrow<SessionMessageEntry>>(entries: &[E]) -> Option<usize> {
    let positions: std::collections::HashMap<_, _> = entries.iter().enumerate()
        .map(|(at, entry)| (entry.borrow().id.as_str(), at)).collect();
    entries.iter().enumerate().filter_map(|(end, entry)| {
        let mark = entry.borrow().turn.as_ref()?;
        Some(positions.get(mark.opened_by.as_str()).copied().filter(|&at| at <= end).unwrap_or(end))
    }).min()
}

pub fn turns<E: Borrow<SessionMessageEntry>>(entries: &[E], running: Option<&str>) -> Vec<Turn> {
    let entries: Vec<&SessionMessageEntry> = entries.iter().map(Borrow::borrow).collect();
    let after_last_mark = entries.iter().rposition(|entry| entry.turn.is_some()).map_or(0, |i| i + 1);
    let running_start = running.and_then(|id| {
        entries.iter().position(|entry| entry.id == id).map(|i| i.max(after_last_mark))
    });
    let openers: std::collections::HashMap<_, _> = entries.iter().enumerate()
        .map(|(at, entry)| (entry.id.as_str(), at)).collect();
    let marked_start = entries.iter().enumerate().filter_map(|(end, entry)| {
        let mark = entry.turn.as_ref()?;
        Some(openers.get(mark.opened_by.as_str()).copied().filter(|&at| at <= end).unwrap_or(end))
    }).min();
    // After marking begins, even a complete segment may belong to an unsettled turn.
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
        // Steers and system rows can separate segments of the same joined reply.
        while let Some(at) = (end + 1..entries.len()).find(|&at| entries[at].role == MessageRole::Assistant) {
            if entries[at].continuation_of.as_deref() != Some(root.id.as_str()) {
                break;
            }
            end = at;
        }
        let following = entries[end + 1..].iter().find(|entry| entry.role != MessageRole::System);
        let boundary = following.is_none_or(|entry| entry.role == MessageRole::User);
        let segments = || entries[i..=end].iter().filter(|entry| entry.role == MessageRole::Assistant);
        let outcome = if segments().any(|entry| entry.status == Some(MessageStatus::Aborted)) {
            Some(TurnOutcome::Interrupted)
        } else if segments().any(|entry| entry.parts.iter().any(|part| matches!(part, MessagePart::Error { .. }))) {
            Some(TurnOutcome::Errored)
        } else if segments().all(|entry| entry.status == Some(MessageStatus::Complete)) {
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
    let marked: Vec<_> = entries.iter().enumerate().filter_map(|(end, entry)| {
        entry.turn.as_ref().map(|mark| (end, mark))
    }).collect();

    // Walk backwards so each opener points to its nearest later mark, rather
    // than a subsequent recovery using the same opener. A range-max tree lets
    // an empty queued turn wait for every older opener in O(log n) per mark.
    let mut next_marks = vec![0usize; entries.len() * 2];
    let mut ordered = Vec::with_capacity(marked.len());
    for &(end, mark) in marked.iter().rev() {
        let opened_at = openers.get(mark.opened_by.as_str()).copied().unwrap_or(end);
        let mut after = end;
        if entries[end].role == MessageRole::User {
            let (mut left, mut right) = (entries.len(), entries.len() + opened_at);
            while left < right {
                if left % 2 == 1 {
                    after = after.max(next_marks[left].saturating_sub(1));
                    left += 1;
                }
                if right % 2 == 1 {
                    right -= 1;
                    after = after.max(next_marks[right].saturating_sub(1));
                }
                left /= 2;
                right /= 2;
            }
        }
        ordered.push(((after, after != end), end, mark));
        if openers.contains_key(mark.opened_by.as_str()) {
            let mut at = entries.len() + opened_at;
            next_marks[at] = end + 1;
            while at > 1 {
                at /= 2;
                next_marks[at] = next_marks[at * 2].max(next_marks[at * 2 + 1]);
            }
        }
    }
    ordered.sort_by_key(|(order, end, _)| (*order, *end));
    for (_, end, mark) in ordered {
        // Reply spans stay disjoint; an early queued user span can overlap them.
        let start = if end < next {
            openers.get(mark.opened_by.as_str()).copied().unwrap_or(end).min(end)
        } else {
            openers.get(mark.opened_by.as_str()).copied()
                .filter(|&at| at >= next && at <= end).unwrap_or(next)
        };
        // A later durable opener proves that an intervening older-build reply
        // is no longer part of an unsettled marked turn. Infer only that gap,
        // never a marked span, queued mark, or the current running turn.
        if start > next && entries[next..start].iter().all(|entry| entry.turn.is_none())
            && running_start.is_none_or(|running| running >= start)
        {
            for mut turn in turns(&entries[next..start], None) {
                turn.start += next;
                turn.end += next;
                out.push(turn);
            }
        }
        out.push(Turn {
            opened_by: Some(mark.opened_by.clone()),
            outcome: Some(mark.outcome),
            start,
            end,
            last_id: last_id(end),
        });
        next = next.max(end + 1);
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
    fn a_queued_opener_before_the_previous_mark_keeps_its_id() {
        use TurnOutcome::Completed;
        let entries = vec![
            user("u1"), user("queued"), marked(assistant("a1"), "u1", Completed),
            marked(assistant("a2"), "queued", Completed),
            entry("s", MessageRole::System), user("u3"), marked(assistant("a3"), "u3", Completed),
        ];
        assert_eq!(turns(&entries, None), vec![
            turn(Some("u1"), Some(Completed), 0, 2, "a1"),
            turn(Some("queued"), Some(Completed), 3, 3, "a2"),
            turn(Some("u3"), Some(Completed), 5, 6, "a3"),
        ]);
    }

    #[test]
    fn early_queued_marks_do_not_infer_partial_replies_or_reorder_responses() {
        use TurnOutcome::*;
        for outcome in [Completed, Interrupted] {
            let entries = vec![
                user("old"), assistant("legacy"),
                user("u1"), assistant("partial"), marked(user("u2"), "u2", outcome),
                marked(assistant("a1"), "u1", Completed),
                marked(assistant("recovery"), "u1", Completed),
                user("u3"), marked(assistant("a3"), "u3", Completed),
            ];
            assert_eq!(marked_turn_start(&entries), Some(2));
            assert_eq!(turns(&entries, None), vec![
                turn(Some("old"), Some(Completed), 0, 1, "legacy"),
                turn(Some("u1"), Some(Completed), 2, 5, "a1"),
                turn(Some("u2"), Some(outcome), 4, 4, "u2"),
                turn(Some("u1"), Some(Completed), 6, 6, "recovery"),
                turn(Some("u3"), Some(Completed), 7, 8, "a3"),
            ]);
        }
    }

    #[test]
    fn an_empty_queued_turn_waits_for_each_older_opener_but_not_its_recovery() {
        use TurnOutcome::*;
        let entries = vec![
            user("u1"), user("u2"), marked(user("u3"), "u3", Interrupted),
            marked(assistant("a1"), "u1", Completed),
            marked(assistant("a2"), "u2", Completed),
            marked(assistant("recovery"), "u1", Completed),
        ];
        assert_eq!(turns(&entries, None), vec![
            turn(Some("u1"), Some(Completed), 0, 3, "a1"),
            turn(Some("u2"), Some(Completed), 4, 4, "a2"),
            turn(Some("u3"), Some(Interrupted), 2, 2, "u3"),
            turn(Some("u1"), Some(Completed), 5, 5, "recovery"),
        ]);
    }

    #[test]
    fn an_empty_queued_turn_can_end_on_a_confirmed_steer() {
        use TurnOutcome::*;
        let entries = vec![
            user("u1"), user("u2"), marked(user("steer"), "u2", Interrupted),
            marked(assistant("a1"), "u1", Completed),
        ];
        assert_eq!(turns(&entries, None), vec![
            turn(Some("u1"), Some(Completed), 0, 3, "a1"),
            turn(Some("u2"), Some(Interrupted), 1, 2, "steer"),
        ]);
        let entries = vec![
            user("u1"), user("u2"), marked(user("steer"), "u1", Interrupted),
            marked(assistant("a2"), "u2", Completed),
        ];
        assert_eq!(turns(&entries, None), vec![
            turn(Some("u1"), Some(Interrupted), 0, 2, "steer"),
            turn(Some("u2"), Some(Completed), 3, 3, "a2"),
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
    fn legacy_continuations_across_steers_have_one_boundary() {
        use TurnOutcome::*;
        let mut steer = user("steer");
        steer.status = None;
        let mut entries = vec![
            user("u"), assistant("a"), steer, assistant("c1"),
            entry("s", MessageRole::System), user("steer2"), assistant("c2"),
            user("next"), assistant("reply"),
        ];
        entries[3].continuation_of = Some("a".into());
        entries[6].continuation_of = Some("a".into());
        for (status, outcome) in [
            (MessageStatus::Complete, Completed),
            (MessageStatus::Aborted, Interrupted),
        ] {
            entries[6].status = Some(status);
            assert_eq!(turns(&entries, None), vec![
                turn(Some("u"), Some(outcome), 0, 6, "a"),
                turn(Some("next"), Some(Completed), 7, 8, "reply"),
            ]);
        }
        entries[6].status = Some(MessageStatus::Streaming);
        assert!(turns(&entries[..7], None).is_empty());
        assert_eq!(turns(&entries[..7], Some("u")), vec![turn(Some("u"), None, 0, 6, "a")]);
        assert_eq!(turns(&entries[..7], Some("steer2")), vec![turn(Some("steer2"), None, 5, 6, "a")]);
    }

    #[test]
    fn an_older_builds_reply_between_marked_turns_is_preserved() {
        use TurnOutcome::Completed;
        let entries = vec![
            user("u1"), marked(assistant("a1"), "u1", Completed),
            user("u2"), assistant("a2"),
            user("u3"), marked(assistant("a3"), "u3", Completed),
        ];
        assert_eq!(turns(&entries, None), vec![
            turn(Some("u1"), Some(Completed), 0, 1, "a1"),
            turn(Some("u2"), Some(Completed), 2, 3, "a2"),
            turn(Some("u3"), Some(Completed), 4, 5, "a3"),
        ]);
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
        let mut running = expected;
        running.push(turn(Some("next"), None, 4, 5, "unmarked"));
        assert_eq!(turns(&entries, Some("next")), running);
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
