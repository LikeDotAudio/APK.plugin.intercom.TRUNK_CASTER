// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The plugin's own tests: the seed, the protocol table, the commands, the
//! publisher's diff, and the Ward-Beck port over a real loopback socket. The
//! routing, crosspoint, trend and label logic keeps the tests it came with.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use apkaudio_contracts::trunk;
use serde_json::Value;

use crate::bus::Publisher;
use crate::runtime::Runtime;
use crate::sdk::Shape;

/// A runtime on a fresh temporary state volume, with the seed laid.
fn runtime(tag: &str) -> (Runtime, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("apk-trunk-caster-test-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    crate::seed::lay(&root).unwrap();
    let shape = Shape { frames_per_protocol: 2, user_ports: 8, casters_per_frame: 4, channels_per_trunk: 4 };
    let mut rt = Runtime::boot(crate::sdk::folders::Layout::new(&root), shape, "test".into(), "HQ".into()).unwrap();
    rt.headless = true;
    (rt, root)
}

fn command(rt: &mut Runtime, body: Value) -> Value {
    serde_json::from_str(&crate::command::answer(rt, body.to_string().as_bytes())).unwrap()
}

#[test]
fn the_seed_carries_the_manuals_and_keeps_an_operator_edit() {
    let (total, manuals) = crate::seed::census();
    assert!(manuals > 20 && total > manuals, "{total} files, {manuals} manuals");
    let root = std::env::temp_dir().join(format!("apk-trunk-caster-seed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    crate::seed::lay(&root).unwrap();
    let fader = root.join("TRUNK-SIMULATOR/fader.json");
    std::fs::write(&fader, "{\"edited\": true}").unwrap();
    let (_, kept) = crate::seed::lay(&root).unwrap();
    assert!(kept >= 1);
    assert_eq!(std::fs::read_to_string(&fader).unwrap(), "{\"edited\": true}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_repertoire_comes_from_the_seed_and_the_table() {
    let (rt, root) = runtime("repertoire");
    let ids: Vec<&str> = rt.repertoire.protocols.iter().map(|p| p.id.as_str()).collect();
    for id in ["dante", "aes67", "2-wire", "sip", "smpte-2110"] {
        assert!(ids.contains(&id), "{id} not discovered in {ids:?}");
    }
    assert!(!rt.state.frames.is_empty());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn connect_then_release_over_the_command_envelope() {
    let (mut rt, root) = runtime("connect");
    let (a, b) = (rt.state.frames[0].id.clone(), rt.state.frames[1].id.clone());
    let r = command(&mut rt, serde_json::json!({"id": "t-1", "verb": "connect", "args": {"who": "Anthony", "from": a, "to": b}}));
    assert_eq!(r["status"], "done", "{r}");
    assert_eq!(r["result"]["status"], "granted", "{r}");
    let conn = r["result"]["connection"]["id"].as_str().unwrap().to_string();
    assert_eq!(conn, "t-1");
    let r = command(&mut rt, serde_json::json!({"id": "t-2", "verb": "release", "args": {"connection": conn}}));
    assert_eq!((r["status"].as_str(), r["result"]["status"].as_str()), (Some("done"), Some("released")), "{r}");
    let r = command(&mut rt, serde_json::json!({"id": "t-3", "verb": "release", "args": {"connection": "nobody"}}));
    assert_eq!(r["status"], "refused");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_broken_body_is_refused_against_its_id() {
    let (mut rt, root) = runtime("refuse");
    let r = command(&mut rt, serde_json::json!({"id": "t-9", "verb": "teleport"}));
    assert_eq!((r["status"].as_str(), r["id"].as_str(), r["ok"].as_bool()), (Some("refused"), Some("t-9"), Some(false)));
    let r = command(&mut rt, serde_json::json!({"id": "t-10", "verb": "clock", "args": {"hour": 25}}));
    assert_eq!(r["status"], "refused");
    let r = command(&mut rt, serde_json::json!({"id": "t-11", "verb": "clock", "args": {"hour": 9.5}}));
    assert_eq!(r["status"], "done", "{r}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn book_rename_and_fader_quick_answer_with_their_documents() {
    let (mut rt, root) = runtime("book");
    let f = rt.state.frames[0].id.clone();
    let r = command(&mut rt, serde_json::json!({"id": "b-1", "verb": "book", "args": {"frame": f, "port": 1, "program": "News", "start_hour": 23.5, "minutes": 30}}));
    assert_eq!(r["status"], "done", "{r}");
    assert_eq!(r["result"]["program"], "News");
    let r = command(&mut rt, serde_json::json!({"id": "r-1", "verb": "rename", "args": {"frame": f, "port": 2, "name": "Director"}}));
    assert_eq!(r["status"], "done", "{r}");
    let r = command(&mut rt, serde_json::json!({"id": "q-1", "verb": "fader_quick", "args": {"speed": 0}}));
    assert_eq!(r["status"], "done", "{r}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_publisher_sends_changes_only_and_erases_what_left() {
    let (mut rt, root) = runtime("publish");
    let mut p = Publisher::default();
    let first = p.pass(&rt);
    let frame_topic = trunk::frame_topic(&rt.state.frames[0].id).unwrap().0;
    assert!(first.iter().any(|(t, b, r)| *t == frame_topic && *r && !b.is_empty()));
    let doc: Value = serde_json::from_slice(&first.iter().find(|(t, _, _)| *t == frame_topic).unwrap().1).unwrap();
    assert!(doc.get("endpoint").is_none() && doc.get("seconds_since_last_connection").is_none());
    assert!(p.pass(&rt).is_empty(), "a second pass with nothing changed sends nothing");

    let (a, b) = (rt.state.frames[0].id.clone(), rt.state.frames[1].id.clone());
    command(&mut rt, serde_json::json!({"id": "c-1", "verb": "connect", "args": {"who": "X", "from": a, "to": b}}));
    let conn_topic = trunk::connection_topic("c-1").unwrap().0;
    let after = p.pass(&rt);
    assert!(after.iter().any(|(t, b, r)| *t == conn_topic && *r && !b.is_empty()));
    command(&mut rt, serde_json::json!({"id": "c-2", "verb": "release", "args": {"connection": "c-1"}}));
    let gone = p.pass(&rt);
    assert!(gone.iter().any(|(t, b, r)| *t == conn_topic && *r && b.is_empty()), "the released connection is erased");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_frame_checks_in_over_the_ward_beck_port() {
    let (mut rt, root) = runtime("wb");
    let frame = rt.state.frames[0].id.clone();
    // A free port: the first of a few that binds (another test run may hold one).
    let base = 40_000 + (std::process::id() % 20_000) as u16;
    let port = (0..20).map(|i| base + i).find(|p| rt.listen_wb(&format!("127.0.0.1:{p}")).is_ok()).expect("a free loopback port");
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    let checkin = trunk::Line::checkin("HQ", &frame, "now @test", 0).render();
    writeln!(s, "{checkin}").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && !rt.remote_list().iter().any(|r| r.frame == frame) {
        rt.tick(0.05).unwrap();
        std::thread::sleep(Duration::from_millis(50));
    }
    let remote = rt.remote_list().into_iter().find(|r| r.frame == frame).expect("the frame checked in");
    assert!(remote.connected && remote.peer.starts_with("127.0.0.1"));
    // Route a call onto that frame: its crosspoints go down the socket.
    let other = rt.state.frames[1].id.clone();
    command(&mut rt, serde_json::json!({"id": "w-1", "verb": "connect", "args": {"who": "Y", "from": frame, "to": other}}));
    rt.tick(0.05).unwrap();
    let mut reader = BufReader::new(s);
    let mut got = String::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && !got.contains("CLOSE") {
        let mut line = String::new();
        if reader.read_line(&mut line).is_ok() {
            got.push_str(&line);
        }
        rt.tick(0.05).unwrap();
    }
    assert!(got.contains(",CLOSE,"), "no CLOSE line came down the port: {got:?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_views_are_retained_documents_sent_only_on_change() {
    let (mut rt, root) = runtime("views");
    let mut views = crate::views::ViewPublisher::default();
    let first = views.pass(&rt);
    let topics: Vec<&str> = first.iter().map(|(t, _, _)| t.as_str()).collect();
    for name in ["Status", "Report", "Regions", "PhoneBook", "Bandwidth", "Captures", "Presets", "Productions", "Globe"] {
        let want = format!("APK.audio/System/Protocols/trunk/View/{name}");
        assert!(topics.contains(&want.as_str()), "{want} missing from {topics:?}");
    }
    assert!(topics.iter().any(|t| t.starts_with("APK.audio/System/Protocols/trunk/View/Taps/")), "no tap strip");
    assert!(first.iter().all(|(_, _, retained)| *retained));
    let report: Value = serde_json::from_slice(&first.iter().find(|(t, _, _)| t.ends_with("/View/Report")).unwrap().1).unwrap();
    assert!(report["markdown"].as_str().unwrap().starts_with('#'));
    // Nothing moved: nothing goes out.
    assert!(views.pass(&rt).is_empty(), "an unchanged view went out again");
    // A connection moves the tap strips of the frames it crosses, and the status.
    let frames: Vec<String> = rt.state.frames.iter().map(|f| f.id.clone()).collect();
    let r = command(&mut rt, serde_json::json!({"id": "v1", "verb": "connect", "args": {"who": "Sam", "from": frames[0], "to": frames[1]}}));
    assert_eq!(r["status"], "done", "{r}");
    let moved: Vec<String> = views.pass(&rt).into_iter().map(|(t, _, _)| t).collect();
    assert!(moved.iter().any(|t| t.ends_with("/View/Status")), "{moved:?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn simulate_writes_a_replayable_day() {
    let (rt, root) = runtime("simulate");
    let out = root.join("replay-out");
    let o = crate::simulate::SimOpts { days: 1, first_day: 0, every: 7200.0, tick_ms: 20_000, out: out.clone(), fader: None };
    crate::simulate::run(&rt.layout, rt.state.shape, "test".into(), "HQ".into(), &o).unwrap();
    let index: Value = serde_json::from_str(&std::fs::read_to_string(out.join("index.json")).unwrap()).unwrap();
    assert_eq!(index["days"], 1);
    let day: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(out.join("day-000.json")).unwrap()).unwrap();
    assert!(!day.is_empty());
    assert!(day[0]["s"].is_object() && day[0]["g"]["trunkList"].is_array(), "{}", day[0]);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_site_erased_by_another_client_is_said_again_and_nothing_else_moves() {
    let (rt, root) = runtime("readback");
    let mut p = Publisher::default();
    let first = p.pass(&rt);
    let sites: Vec<&String> = first.iter().map(|(t, _, _)| t).filter(|t| t.contains("/trunk/Site/")).collect();
    assert_eq!(sites.len(), rt.sites.sites.len(), "every site is a retained document");
    assert!(p.pass(&rt).iter().all(|(t, _, _)| !t.contains("/Site/")), "an unchanged site went out again");
    // Somebody clears one on the broker; the readback tells the publisher.
    let lost = sites[0].clone();
    assert!(p.forget(&lost));
    let again = p.pass(&rt);
    let resent: Vec<&String> = again.iter().map(|(t, _, _)| t).filter(|t| t.contains("/Site/")).collect();
    assert_eq!(resent, vec![&lost], "only the erased site is said again");
    // Its own erasures are not "lost": nothing is held for them.
    assert!(!p.forget("APK.audio/System/Protocols/trunk/Site/nowhere"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_retained_document_the_caster_does_not_hold_is_stale() {
    let (rt, root) = runtime("stale");
    let docs = Publisher::documents(&rt);
    let views = crate::views::documents(&rt);
    let held = docs.keys().next().unwrap().clone();
    let view = views.keys().next().unwrap().clone();
    let old = "APK.audio/System/Protocols/trunk/Connection/c-from-an-earlier-run".to_string();
    let stale = crate::bus::stale_topics(&[held, view, old.clone(), old.clone()], &docs, &views);
    assert_eq!(stale, vec![old], "only the document nobody holds is erased, once");
    let _ = std::fs::remove_dir_all(root);
}
