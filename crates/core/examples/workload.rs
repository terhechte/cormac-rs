//! Profile the host snapshot and browser delta paths without launching real agents.
use cormac_core::{Agent, Chat, Delta, Edit, Line, Snapshot};
use serde_json::json;
use std::{hint::black_box, time::Instant};

fn fixture() -> Snapshot {
    let mut state = Snapshot::default();
    let w = &mut state.workspace;
    for project in 0..8 {
        w.edit(Edit::Project(format!("/tmp/project-{project}")))
            .unwrap();
        for card in 1..12 {
            let agent = (card % 2 == 1).then(|| Agent {
                launch: "codex-acp".into(),
                session: Some(format!("sample-{project}-{card}")),
                model: String::new(),
                mode: String::new(),
                effort: String::new(),
            });
            let id = w
                .edit(Edit::Card {
                    project: w.selected,
                    after: None,
                    agent,
                })
                .unwrap()
                .unwrap();
            if card % 2 == 1 {
                state.chats.insert(
                    id,
                    Chat {
                        ready: true,
                        busy: true,
                        lines: (0..100)
                            .map(|row| Line {
                                tool: None,
                                label: "Assistant".into(),
                                text: format!(
                                    "Sample {project}/{card}/{row} {}",
                                    "Streaming code and tool output. ".repeat(6)
                                ),
                            })
                            .collect(),
                        ..Default::default()
                    },
                );
            }
        }
    }
    assert!(w.valid());
    state
}

fn timings(mut samples: Vec<u128>) -> serde_json::Value {
    samples.sort_unstable();
    json!({"median_us":samples[samples.len()/2],"p95_us":samples[samples.len()*95/100]})
}

fn main() {
    let mut host = fixture();
    let ids: Vec<_> = host.chats.keys().copied().collect();
    let mut client = host.clone();
    let mut last = host.clone();
    let mut seq = 0;
    let mut full = Vec::new();
    let mut snapshot_bytes = 0;
    for _ in 0..30 {
        let start = Instant::now();
        let data = serde_json::to_vec(black_box(&host)).unwrap();
        snapshot_bytes = data.len();
        let decoded: Snapshot = serde_json::from_slice(&data).unwrap();
        full.push(start.elapsed().as_micros());
        assert_eq!(decoded, host);
    }
    let mut publish = vec![];
    let mut sync = vec![];
    let mut max_bytes = 0;
    for i in 0..500 {
        let id = ids[i % ids.len()];
        host.chats
            .get_mut(&id)
            .unwrap()
            .lines
            .last_mut()
            .unwrap()
            .text
            .push_str(" token");
        let start = Instant::now();
        let next = black_box(&host).clone();
        publish.push(start.elapsed().as_micros());
        let start = Instant::now();
        let delta = Delta::between(seq, &last, &next).unwrap();
        let data = serde_json::to_vec(&delta).unwrap();
        let decoded: Delta = serde_json::from_slice(&data).unwrap();
        assert!(decoded.apply(&mut seq, &mut client));
        sync.push(start.elapsed().as_micros());
        max_bytes = max_bytes.max(data.len());
        last = next;
    }
    assert_eq!(client, host);
    assert!(
        max_bytes < 1024,
        "Single-token update included redundant data"
    );
    println!(
        "{}",
        json!({
            "projects":host.workspace.projects.len(),
            "cards":host.workspace.projects.iter().map(|p|p.cards.len()).sum::<usize>(),
            "agents":ids.len(),"updates":seq,"snapshot_bytes":snapshot_bytes,
            "max_delta_bytes":max_bytes,"snapshot_roundtrip":timings(full),
            "publish_clone":timings(publish),"delta_roundtrip":timings(sync)
        })
    );
}
