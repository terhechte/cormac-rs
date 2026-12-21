//! Connection-local deltas. A workspace revision alone cannot order updates
//! to running agents, activity, errors or indexing progress.
use super::*;

// Host browser attachment now resumes the existing page. A v2 viewer
// navigates on every connection and would reset another viewer's live form.
pub const WIRE_VERSION: u32 = 3;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Delta {
    base: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<Workspace>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    chats: BTreeMap<Id, Option<ChatChange>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    errors: Option<BTreeMap<Id, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    indexing: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    activity: Option<Vec<(Id, String)>>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ChatChange {
    // All chat fields except transcript. Omitted on text-only events.
    #[serde(skip_serializing_if = "Option::is_none")]
    header: Option<Chat>,
    // Retain a common prefix, optionally extend its last row, then replace
    // the suffix. This also handles rewrites, truncation and coalesced events.
    keep: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    append: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rows: Vec<Line>,
}

impl Chat {
    fn header(&self) -> Self {
        Self {
            status: self.status.clone(),
            busy: self.busy,
            ready: self.ready,
            attention: self.attention,
            lines: Vec::new(),
            permission: self.permission.clone(),
            efforts: self.efforts.clone(),
            models: self.models.clone(),
            images: self.images,
            modes: self.modes.clone(),
            mode: self.mode.clone(),
        }
    }
}

impl ChatChange {
    fn between(prev: Option<&Chat>, next: &Chat) -> Self {
        let header = next.header();
        let old = prev.map_or(&[][..], |c| c.lines.as_slice());
        let mut keep = old
            .iter()
            .zip(&next.lines)
            .take_while(|(a, b)| a == b)
            .count();
        let mut append = String::new();
        if let (Some(a), Some(b)) = (old.get(keep), next.lines.get(keep))
            && a.label == b.label
            && a.tool == b.tool
            && let Some(suffix) = b.text.strip_prefix(&a.text)
        {
            keep += 1;
            append = suffix.to_owned();
        }
        Self {
            header: prev.is_none_or(|c| c.header() != header).then_some(header),
            keep,
            append,
            rows: next.lines[keep..].to_vec(),
        }
    }
}

impl Delta {
    pub fn between(base: u64, old: &Snapshot, new: &Snapshot) -> Option<Self> {
        if old == new {
            return None;
        }
        let mut chats = BTreeMap::new();
        for (id, chat) in &new.chats {
            let prev = old.chats.get(id);
            if prev != Some(chat) {
                chats.insert(*id, Some(ChatChange::between(prev, chat)));
            }
        }
        for id in old.chats.keys() {
            if !new.chats.contains_key(id) {
                chats.insert(*id, None);
            }
        }
        Some(Self {
            base,
            workspace: (old.workspace != new.workspace).then(|| new.workspace.clone()),
            chats,
            errors: (old.errors != new.errors).then(|| new.errors.clone()),
            indexing: (old.indexing != new.indexing).then(|| new.indexing.clone()),
            activity: (old.activity != new.activity).then(|| new.activity.clone()),
        })
    }

    /// Reject a gap or inconsistent row count before changing any client state.
    pub fn apply(self, sequence: &mut u64, state: &mut Snapshot) -> bool {
        if self.base != *sequence || *sequence == u64::MAX {
            return false;
        }
        for (id, change) in &self.chats {
            let prev = state.chats.get(id);
            match change {
                None if prev.is_none() => return false,
                Some(c)
                    if c.keep > prev.map_or(0, |p| p.lines.len())
                        || (prev.is_none() && c.header.is_none())
                        || (c.keep == 0 && !c.append.is_empty()) =>
                {
                    return false;
                }
                _ => {}
            }
        }
        if let Some(w) = self.workspace {
            state.workspace = w;
        }
        if let Some(e) = self.errors {
            state.errors = e;
        }
        if let Some(i) = self.indexing {
            state.indexing = i;
        }
        if let Some(a) = self.activity {
            state.activity = a;
        }
        for (id, change) in self.chats {
            let Some(c) = change else {
                state.chats.remove(&id);
                continue;
            };
            let chat = state.chats.entry(id).or_default();
            if let Some(mut header) = c.header {
                header.lines = std::mem::take(&mut chat.lines);
                *chat = header;
            }
            chat.lines.truncate(c.keep);
            if !c.append.is_empty() {
                chat.lines[c.keep - 1].text.push_str(&c.append);
            }
            chat.lines.extend(c.rows);
        }
        *sequence += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(text: &str) -> Line {
        Line {
            tool: None,
            label: "agent".into(),
            text: text.into(),
        }
    }

    #[test]
    fn tool_status_and_result_updates_round_trip_without_changing_title() {
        let mut before = Snapshot::default();
        let mut line = row("Lookup");
        line.tool = Some(Box::new(Tool {
            id: "x".into(),
            status: "Running".into(),
            ..Default::default()
        }));
        before.chats.entry(3).or_default().lines = vec![line, row("Following message")];
        let mut next = before.clone();
        let tool = next.chats.get_mut(&3).unwrap().lines[0]
            .tool
            .as_mut()
            .unwrap();
        tool.status = "Completed".into();
        tool.output = "ok".into();
        let mut seq = 1;
        assert!(
            Delta::between(seq, &before, &next)
                .unwrap()
                .apply(&mut seq, &mut before)
        );
        assert_eq!(before, next);
    }

    #[test]
    fn streams_only_the_new_bytes_and_rejects_repeated_or_skipped_updates() {
        let mut old = Snapshot::default();
        old.chats.entry(3).or_default().lines =
            vec![row(&"x".repeat(300_000)), row(&"🌊".repeat(8192))];
        let mut next = old.clone();
        next.chats.get_mut(&3).unwrap().lines[1].text.push_str(" ✓");
        let bytes = serde_json::to_vec(&Delta::between(1, &old, &next).unwrap()).unwrap();
        assert!(bytes.len() < 100);
        let patch = || serde_json::from_slice::<Delta>(&bytes).unwrap();
        let mut seq = 0;
        assert!(!patch().apply(&mut seq, &mut old));
        seq = 1;
        assert!(patch().apply(&mut seq, &mut old));
        assert!(!patch().apply(&mut seq, &mut old));
        assert_eq!(next, old);
        assert!(Delta::between(seq, &old, &next).is_none());
    }

    #[test]
    fn coalesced_changes_rewrites_deletions_and_bad_offsets() {
        let mut seq = 0;
        let mut old = Snapshot::default();
        let mut next = old.clone();
        next.chats.entry(7).or_default().lines = vec![row("a"), row("b")];
        next.chats.entry(8).or_default().busy = true;
        next.workspace.revision = 42;
        next.activity.push((7, "running".into()));
        next.errors.insert(9, "error".into());
        next.indexing = "done".into();
        for n in 0..4 {
            match n {
                1 => {
                    let c = next.chats.get_mut(&7).unwrap();
                    c.lines = vec![row("a!"), row("B"), row("new")];
                    c.permission = Some(Permission {
                        id: 8,
                        title: "allow".into(),
                        choices: vec![],
                    });
                    next.chats.remove(&8);
                    next.errors.clear();
                }
                2 => next.chats.get_mut(&7).unwrap().lines.truncate(1),
                3 => next.chats.clear(),
                _ => {}
            }
            let delta = Delta::between(seq, &old, &next).unwrap();
            let delta: Delta =
                serde_json::from_slice(&serde_json::to_vec(&delta).unwrap()).unwrap();
            assert!(delta.apply(&mut seq, &mut old));
            assert_eq!(next, old);
        }
        let malformed: Delta =
            serde_json::from_str(r#"{"base":4,"indexing":"oops","chats":{"7":{"keep":4}}}"#)
                .unwrap();
        assert!(!malformed.apply(&mut seq, &mut old));
        assert_eq!(old, next);
    }
}
