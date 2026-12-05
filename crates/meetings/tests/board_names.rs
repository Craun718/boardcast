//! People on a meeting's boards follow a rename: in Settings › People, in the meeting itself, and in a meeting
//! saved before the rename and opened after it.

use alcyo_board::graph::{Graph, Kind, NodeData, Ordered, Utterance};
use alcyo_board::names::{self, Meeting, Person, Roster};
use alcyo_meetings::{Live, Store};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

fn roster(name: &str) -> Roster {
    Roster { people: vec![Person { id: "p1".into(), name: name.into(), aliases: vec!["小翔".into()] }] }
}

fn people_file(dir: &Path, name: &str) {
    std::fs::create_dir_all(dir).unwrap();
    let file = json!({ "people": [{ "id": "p1", "name": name, "aliases": [{ "text": "小翔" }], "created": 1 }] });
    std::fs::write(dir.join("people.json"), serde_json::to_vec(&file).unwrap()).unwrap();
}

fn item(id: &str, label: &str, by: &str) -> alcyo_board::graph::Node {
    let mut extra = Map::new();
    extra.insert("by".into(), json!(by));
    Ordered::new(NodeData { id: id.into(), label: label.into(), aliases: vec![], kind: Kind::Item, parent: None, group: None, marks: vec![], icon: None, ink: "ink".into(), extra })
}

/// A meeting where 李翔 and speaker B talk, and the model wrote "我" and a nickname.
fn meeting(saved: &Roster) -> Live {
    let mut live = Live::new();
    live.add_line(Some("李翔"), "我来负责部署", Some(1));
    live.add_line(Some("B"), "小翔那边的接口我来测", Some(1));
    let mut g = Graph::default();
    g.nodes.push(item("n1", "我负责部署", "李翔"));
    g.nodes.push(item("n2", "我测小翔的接口", "B"));
    let m = Meeting { roster: saved, speakers: live.speakers(), english: false };
    let lines = [Utterance { speaker: Some("B".into()), text: "小翔那边的接口我来测".into(), pointing: vec![] }];
    names::name_board(&Graph::default(), &mut g, &m, &lines, &[]);
    live.change_board(g, Value::Null);
    live
}

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("alcyo-names-{name}-{}", std::process::id()))
}

#[test]
fn the_board_writes_people_by_their_names() {
    let live = meeting(&roster("李翔"));
    assert_eq!(live.graph.nodes[0].label, "李翔负责部署");
    assert_eq!(live.graph.nodes[1].label, "说话人 B测李翔的接口");
}

#[test]
fn a_rename_in_settings_reaches_the_open_meeting() {
    let mut live = meeting(&roster("李翔"));
    // A label from before references, written by hand.
    let mut g = live.graph.clone();
    g.nodes.push(item("n3", "李翔：回顾", "B"));
    g.nodes[2].ink = "hand".into();
    live.change_board(g, Value::Null);
    assert!(live.refresh_names(&roster("李翔"), &roster("李晓翔")));
    let labels: Vec<&str> = live.graph.nodes.iter().map(|n| n.label.as_str()).collect();
    assert_eq!(labels, ["李晓翔负责部署", "说话人 B测李晓翔的接口", "李晓翔：回顾"]);
    // The replay record says the same.
    let steps = json!(live.snapshot()["steps"]).to_string();
    assert!(steps.contains("李晓翔负责部署") && !steps.contains("\"李翔负责部署\""), "{steps}");
    assert!(!live.refresh_names(&roster("李晓翔"), &roster("李晓翔")), "nothing more to change");
}

#[test]
fn a_rename_in_the_meeting_reaches_its_boards() {
    let mut live = meeting(&roster("李翔"));
    live.rename_speaker("B", "赵工");
    assert_eq!(live.graph.nodes[1].label, "赵工测李翔的接口");
    // The person, renamed in this meeting only, is written by the meeting's name for them.
    live.rename_speaker("李翔", "翔哥");
    assert_eq!(live.graph.nodes[0].label, "翔哥负责部署");
    assert_eq!(live.snapshot()["graph"]["nodes"][1]["label"], "赵工测翔哥的接口");
}

#[test]
fn a_saved_meeting_opened_after_a_rename_shows_the_new_name() {
    let dir = temp("saved");
    people_file(&dir, "李翔");
    let store = Store::new(dir.clone());
    let mut live = meeting(&roster("李翔"));
    let id = live.id().to_string();
    let rev = store.save(&id, live.snapshot(), &live.origin, 0).unwrap();
    live.saved(rev);
    // Renamed in Settings while the meeting was closed.
    people_file(&dir, "李晓翔");
    let back = Live::from_loaded(store.load(&id).unwrap().unwrap());
    assert_eq!(back.graph.nodes[0].label, "李晓翔负责部署");
    assert_eq!(back.graph.nodes[1].label, "说话人 B测李晓翔的接口");
    assert_eq!(back.title(), "李晓翔负责部署", "a title the board gave it follows");
    let pages = back.board_pages();
    assert_eq!(pages[0].0.nodes[0].label, "李晓翔负责部署");
    // Deleted from Settings: the last name they had stays.
    std::fs::write(dir.join("people.json"), b"{\"people\": []}").unwrap();
    let back = Live::from_loaded(store.load(&id).unwrap().unwrap());
    assert_eq!(back.graph.nodes[0].label, "李翔负责部署", "the file keeps the name it was saved with");
    let _ = std::fs::remove_dir_all(dir);
}
