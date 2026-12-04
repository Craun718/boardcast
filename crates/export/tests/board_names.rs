//! A meeting exported after someone in it was renamed in Settings › People shows the new name on its board.

use alcyo_board::graph::{Graph, Kind, NodeData, Ordered, Utterance};
use alcyo_board::names::{self, Meeting, Person, Roster};
use alcyo_meetings::{Live, Store};
use serde_json::{json, Map, Value};
use std::path::Path;

fn people_file(dir: &Path, name: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("people.json"), json!({ "people": [{ "id": "p7", "name": name, "created": 1 }] }).to_string()).unwrap();
}

#[test]
fn the_markdown_export_shows_the_new_name() {
    let dir = std::env::temp_dir().join(format!("alcyo-names-export-{}", std::process::id()));
    people_file(&dir, "Nora Lind");
    let store = Store::new(dir.clone());
    let mut live = Live::new();
    live.add_line(Some("Nora Lind"), "I'll write the release notes", Some(1));
    let mut extra = Map::new();
    extra.insert("by".into(), json!("Nora Lind"));
    let mut g = Graph::default();
    g.nodes.push(Ordered::new(NodeData { id: "n1".into(), label: "I'll write release notes".into(), aliases: vec![], kind: Kind::Topic, parent: None, group: None, marks: vec![], icon: None, ink: "ink".into(), extra }));
    let roster = Roster { people: vec![Person { id: "p7".into(), name: "Nora Lind".into(), aliases: vec![] }] };
    let lines = [Utterance { speaker: Some("Nora Lind".into()), text: "I'll write the release notes".into(), pointing: vec![] }];
    names::name_board(&Graph::default(), &mut g, &Meeting { roster: &roster, speakers: vec!["Nora Lind".into()], english: true }, &lines, &[]);
    live.change_board(g, Value::Null);
    let id = live.id().to_string();
    store.save(&id, live.snapshot(), &live.origin, 0).unwrap();

    people_file(&dir, "Nora Lindqvist");
    let back = Live::from_loaded(store.load(&id).unwrap().unwrap());
    let (doc, _) = alcyo_export::words_and_boards(&back, true, &alcyo_export::kept_text, &[], &|_| None);
    let md = alcyo_export::markdown::markdown(&doc, 0);
    assert!(md.contains("Nora Lindqvist will write release notes"), "{md}");
    assert!(!md.contains("I'll write release notes") && !md.contains("Nora Lind will"), "{md}");
    let _ = std::fs::remove_dir_all(dir);
}
