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
    let frame_topic = trunk::frame_doc_topic(&rt.state.frames[0].id).unwrap().0;
    assert!(first.iter().any(|(t, b, r)| *t == frame_topic && *r && !b.is_empty()));
    let doc = trunk::parse_frame_doc(std::str::from_utf8(&first.iter().find(|(t, _, _)| *t == frame_topic).unwrap().1).unwrap()).unwrap();
    let device = doc.device.expect("the frame's own advertisement is folded in");
    assert!(device.get("endpoint").is_none() && device.get("seconds_since_last_connection").is_none());
    assert!(device["advertised_at"].as_str().is_some_and(|a| !a.is_empty()), "stamped when sent");
    assert!(p.pass(&rt).is_empty(), "a second pass with nothing changed sends nothing");
    // 0.8.0: none of the 0.7.0 per-thing families is written any more.
    for old in ["/trunk/Device/Frame/", "/trunk/Trunk/", "/trunk/Connection/", "/trunk/Crosspoint/"] {
        assert!(first.iter().all(|(t, _, _)| !t.contains(old)), "{old} is folded into trunk/Frame/{{frame}}");
    }

    let (a, b) = (rt.state.frames[0].id.clone(), rt.state.frames[1].id.clone());
    command(&mut rt, serde_json::json!({"id": "c-1", "verb": "connect", "args": {"who": "X", "from": a, "to": b}}));
    let a_topic = trunk::frame_doc_topic(&a).unwrap().0;
    let after = p.pass(&rt);
    assert_eq!(after.iter().filter(|(t, _, _)| *t == a_topic).count(), 1, "a frame goes out once per pass, however much of it moved");
    let held = trunk::parse_frame_doc(std::str::from_utf8(&after.iter().find(|(t, _, _)| *t == a_topic).unwrap().1).unwrap()).unwrap();
    assert!(held.connections.contains_key("c-1"), "the connection sits in its from_frame's document");
    assert!(held.crosspoints.as_ref().is_some_and(|x| x["seq"].as_u64().is_some() && x["closed"].as_array().is_some_and(|c| !c.is_empty())));
    // Every trunk and every connection is in exactly one document.
    let all: Vec<trunk::FrameDoc> = Publisher::frame_docs(&rt).into_values().collect();
    assert_eq!(all.iter().map(|d| d.connections.len()).sum::<usize>(), rt.state.connections.len());
    assert_eq!(all.iter().map(|d| d.trunks.len()).sum::<usize>(), rt.state.trunks.len());
    command(&mut rt, serde_json::json!({"id": "c-2", "verb": "release", "args": {"connection": "c-1"}}));
    let gone = p.pass(&rt);
    let later = gone.iter().find(|(t, _, _)| *t == a_topic).map(|(_, b, _)| trunk::parse_frame_doc(std::str::from_utf8(b).unwrap()).unwrap());
    let later = later.expect("the frame moved: its connection left");
    assert!(!later.connections.contains_key("c-1"), "the released connection leaves its frame's document");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_frame_with_nothing_left_is_erased() {
    let (rt, root) = runtime("erase");
    let mut p = Publisher::default();
    p.pass(&rt);
    let ghost = trunk::frame_doc_topic("gone-01").unwrap().0;
    p.retained.insert(ghost.clone(), "{}".into());
    let out = p.pass(&rt);
    assert!(out.iter().any(|(t, b, r)| *t == ghost && *r && b.is_empty()), "a frame the runtime no longer has is erased");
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
    // 0.8.0: what a 0.7.0 caster retained per device frame, trunk, connection
    // and crosspoint frame is nobody's now — the readback erases it.
    let f = rt.state.frames[0].id.clone();
    let legacy: Vec<String> = [trunk::frame_topic(&f), trunk::crosspoints_topic(&f), trunk::trunk_topic("trunk-00001"), trunk::connection_topic("c-1")]
        .into_iter()
        .map(|t| t.unwrap().0)
        .collect();
    let mut want = legacy.clone();
    want.sort();
    assert_eq!(crate::bus::stale_topics(&legacy, &docs, &views), want);
    assert!(docs.contains_key(&trunk::frame_doc_topic(&f).unwrap().0), "the folded document is held");
    let _ = std::fs::remove_dir_all(root);
}

/// ROAD-3457: what a running fader puts on the broker, measured offline (no
/// broker): the real shape and seed, the fader at 60×, one Ward-Beck remote
/// hosting EVERY frame (an upper bound: the sim hosts the protocols it knows),
/// the agent's own cadence (tick 250 ms, publish 1 s, views 5 s). Prints
/// messages per wall second per family. Real time, so ignored:
///   cargo test -p apkaudio-trunk_caster -- --ignored --nocapture bus_load
#[test]
#[ignore]
fn bus_load_of_a_running_fader() {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::{Arc, Mutex};
    let secs: u64 = std::env::var("APK_BUS_LOAD_S").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
    // APK_BUS_LOAD_WARM_S: wall seconds run before the measurement starts (default 5). The load
    // grows with what a running day has accumulated (parked lines, leases, trunks), so a busy hour
    // is measured after the fader has run into it: start 10, warm 300 = measure 15:00-16:00.
    let warm_s: u64 = std::env::var("APK_BUS_LOAD_WARM_S").ok().and_then(|v| v.parse().ok()).unwrap_or(5);
    let s = crate::Settings::from_ini(crate::CONFIG_INI).unwrap();
    let root = std::env::temp_dir().join(format!("apk-trunk-caster-load-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    crate::seed::lay(&root).unwrap();
    let fader = root.join("TRUNK-SIMULATOR/fader.json");
    let mut f: Value = serde_json::from_str(&std::fs::read_to_string(&fader).unwrap()).unwrap();
    f["running"] = true.into();
    // APK_BUS_LOAD_HOUR: the simulated hour to start at (the load follows the day; 19 = the Olympics peak).
    if let Some(h) = std::env::var("APK_BUS_LOAD_HOUR").ok().and_then(|v| v.parse::<f64>().ok()) {
        f["day"]["start_hour"] = h.into();
    }
    std::fs::write(&fader, f.to_string()).unwrap();
    let mut rt = Runtime::boot(crate::sdk::folders::Layout::new(&root), s.shape, "test".into(), "HQ".into()).unwrap();
    let base = 41_000 + (std::process::id() % 20_000) as u16;
    let port = (0..20).map(|i| base + i).find(|p| rt.listen_wb(&format!("127.0.0.1:{p}")).is_ok()).unwrap();
    let mut sock = TcpStream::connect(("127.0.0.1", port)).unwrap();
    for fr in &rt.state.frames {
        writeln!(sock, "{}", trunk::Line::checkin("HQ", &fr.id, "now @load", 0).render()).unwrap();
    }
    let heard: Arc<Mutex<Vec<trunk::Line>>> = Arc::default();
    {
        let heard = heard.clone();
        let reader = BufReader::new(sock.try_clone().unwrap());
        std::thread::spawn(move || {
            for l in reader.lines().map_while(Result::ok) {
                if let Ok(l) = trunk::Line::parse(&l)
                    && !l.is_checkin()
                {
                    heard.lock().unwrap().push(l);
                }
            }
        });
    }
    let mut publisher = Publisher::default();
    let mut views = crate::views::ViewPublisher::default();
    let mut fam: BTreeMap<String, u64> = BTreeMap::new();
    // Payload bytes per family: folding trades messages for bigger documents (0.8.0).
    let mut fam_bytes: BTreeMap<String, u64> = BTreeMap::new();
    let mut moved: BTreeMap<String, u64> = BTreeMap::new();
    let mut said: BTreeSet<String> = BTreeSet::new();
    let (mut lines, mut line_batches, mut ack_batches, mut local) = (0u64, 0u64, 0u64, 0u64);
    // Per protocol (contracts 0.7.0): one message per protocol per flush.
    let (mut line_proto, mut ack_proto) = (0u64, 0u64);
    // The sim's SimFrame state, modelled: a frame is dirty when it applied a
    // line (a local one), and every frame at each check-in (checkin_s = 20);
    // per frame (0.6.0) each dirty frame once a second, per protocol (0.7.0)
    // each protocol with a dirty frame once a second.
    let (mut state_frame, mut state_proto) = (0u64, 0u64);
    let mut dirty: BTreeSet<String> = BTreeSet::new();
    let mut last_state = Instant::now();
    let mut last_checkin = Instant::now();
    let protocol_of: BTreeMap<String, String> = rt.state.frames.iter().map(|f| (f.id.clone(), f.protocol.clone())).collect();
    let n_protocols = protocol_of.values().collect::<BTreeSet<_>>().len() as u64;
    // Which top-level fields made a retained document "changed".
    let mut prev: std::collections::HashMap<String, Value> = Default::default();
    let mut fields: BTreeMap<String, u64> = BTreeMap::new();
    // How long a document lived between its first word and its erasure, in passes.
    let mut born: std::collections::HashMap<String, Instant> = Default::default();
    let mut lifetimes: BTreeMap<String, u64> = BTreeMap::new();
    let mut warm = true;
    let (start, mut last) = (Instant::now(), Instant::now());
    let mut n = 0u64;
    let mut measured_from = Instant::now();
    while start.elapsed() < Duration::from_secs(secs + warm_s) {
        let now = Instant::now();
        rt.tick(now.duration_since(last).as_secs_f64()).unwrap();
        last = now;
        for p in Runtime::flush(rt.take_writes()) {
            let _ = std::fs::remove_file(p);
        }
        std::thread::sleep(Duration::from_millis(15));
        let got: Vec<trunk::Line> = std::mem::take(&mut *heard.lock().unwrap());
        // The 5 s warm-up (boot, every frame's first documents) is not the steady load.
        if warm && start.elapsed() >= Duration::from_secs(warm_s) {
            warm = false;
            fam.clear();
            fam_bytes.clear();
            moved.clear();
            (lines, line_batches, ack_batches, local) = (0, 0, 0, 0);
            (line_proto, ack_proto, state_frame, state_proto) = (0, 0, 0, 0);
            fields.clear();
            lifetimes.clear();
            measured_from = Instant::now();
        }
        // Each line went to its frame and, end to end, to its far frame too:
        // one MQTT twin per delivery, one batch per frame per burst.
        let mut frames: BTreeSet<&str> = BTreeSet::new();
        let mut acked: BTreeSet<&str> = BTreeSet::new();
        for l in &got {
            lines += 1;
            frames.insert(&l.frame);
            if l.is_local() {
                local += 1;
                acked.insert(&l.frame);
            } else {
                frames.insert(&l.out_frame);
            }
        }
        line_batches += frames.len() as u64;
        ack_batches += acked.len() as u64;
        line_proto += frames.iter().filter_map(|f| protocol_of.get(*f)).collect::<BTreeSet<_>>().len() as u64;
        ack_proto += acked.iter().filter_map(|f| protocol_of.get(*f)).collect::<BTreeSet<_>>().len() as u64;
        dirty.extend(acked.iter().map(|f| f.to_string()));
        if last_checkin.elapsed() >= Duration::from_secs(20) {
            last_checkin = Instant::now();
            dirty.extend(protocol_of.keys().cloned());
        }
        if last_state.elapsed() >= Duration::from_secs(1) {
            last_state = Instant::now();
            state_frame += dirty.len() as u64;
            state_proto += dirty.iter().filter_map(|f| protocol_of.get(f)).collect::<BTreeSet<_>>().len() as u64;
            dirty.clear();
        }
        if n.is_multiple_of(s.publish.as_millis() as u64 / s.tick.as_millis() as u64) {
            for (t, body, _) in publisher.pass(&rt) {
                let rest = t.trim_start_matches("APK.audio/System/Protocols/trunk/");
                let key = if rest.starts_with("Event/") { rest.to_string() } else { rest.split('/').next().unwrap_or("").to_string() };
                *fam.entry(key.clone()).or_default() += 1;
                *fam_bytes.entry(key.clone()).or_default() += (t.len() + body.len()) as u64;
                // How a document moved: first said, changed, or erased.
                let how = if body.is_empty() { "erased" } else if said.insert(t.clone()) { "new" } else { "changed" };
                if how == "new" {
                    born.insert(t.clone(), Instant::now());
                } else if how == "erased"
                    && let Some(b) = born.remove(&t)
                {
                    let secs = b.elapsed().as_secs_f64().round() as u64;
                    let bucket = match secs { 0..=1 => "1", 2 => "2", 3 => "3", 4..=5 => "4-5", 6..=10 => "6-10", _ => ">10" };
                    *lifetimes.entry(format!("{key} lived {bucket:>4} s")).or_default() += 1;
                }
                if body.is_empty() {
                    said.remove(&t);
                    prev.remove(&t);
                } else if let Ok(v) = serde_json::from_slice::<Value>(&body) {
                    if how == "changed"
                        && let (Some(a), Some(b)) = (prev.get(&t).and_then(Value::as_object), v.as_object())
                    {
                        for (k, x) in b {
                            if a.get(k) != Some(x) {
                                *fields.entry(format!("{key}.{k}")).or_default() += 1;
                            }
                        }
                    }
                    prev.insert(t.clone(), v);
                }
                *moved.entry(format!("{key} {how}")).or_default() += 1;
            }
        }
        if n.is_multiple_of(s.views.as_millis() as u64 / s.tick.as_millis() as u64) {
            for (t, body, _) in views.pass(&rt) {
                *fam.entry("View/*".into()).or_default() += 1;
                *fam_bytes.entry("View/*".into()).or_default() += (t.len() + body.len()) as u64;
            }
        }
        n += 1;
        let spent = now.elapsed();
        if spent < s.tick {
            std::thread::sleep(s.tick - spent);
        }
    }
    let wall = measured_from.elapsed().as_secs_f64();
    let rate = |x: u64| x as f64 / wall;
    let own: u64 = fam.values().sum();
    println!("bus load over {wall:.0} s wall at {}× ({} frames, clock {} at the end, {} connections live):", rt.fader.speed, rt.state.frames.len(), rt.clock(), rt.state.connections.len());
    for (k, v) in &fam {
        println!("  caster trunk/{k:<14} {:>8.1} msg/s {:>9.1} kB/s", rate(*v), rate(fam_bytes.get(k).copied().unwrap_or(0)) / 1000.0);
    }
    println!("  caster own total         {:>8.1} msg/s {:>9.1} kB/s", rate(own), rate(fam_bytes.values().sum()) / 1000.0);
    for (k, v) in &moved {
        println!("    {k:<24} {:>8.1} msg/s", rate(*v));
    }
    println!("  Ward-Beck deliveries     {:>8.1} lines/s ({:.1} local, acked)", rate(lines), rate(local));
    println!("  …/line  per line (0.5.0) {:>8.1} msg/s   batched (0.6.0) {:>8.1} msg/s", rate(lines), rate(line_batches));
    println!("  …/ack   per line (0.5.0) {:>8.1} msg/s   batched (0.6.0) {:>8.1} msg/s", rate(local), rate(ack_batches));
    println!("  line per protocol (0.7.0) {:>7.1} msg/s   ack per protocol (0.7.0) {:>7.1} msg/s   ({n_protocols} protocols)", rate(line_proto), rate(ack_proto));
    println!("  sim state per frame (0.6.0) {:>5.1} msg/s   per protocol (0.7.0) {:>7.1} msg/s", rate(state_frame), rate(state_proto));
    for (k, v) in &lifetimes {
        println!("    {k:<34} {:>8.1} /s", rate(*v));
    }
    let mut by: Vec<(&String, &u64)> = fields.iter().collect();
    by.sort_by(|a, b| b.1.cmp(a.1));
    println!("  changed documents, by field that moved (a document can count under several):");
    for (k, v) in by.into_iter().take(20) {
        println!("    {k:<34} {:>8.1} /s", rate(*v));
    }
    let _ = std::fs::remove_dir_all(root);
}

/// ROAD-3469: the incremental pass (only frames whose inputs moved are
/// rebuilt) says exactly what a pass rebuilding every frame says, pass after
/// pass, through a running fader, commands, a forgotten document and a stop.
#[test]
fn an_incremental_pass_says_what_a_full_pass_says() {
    let (mut rt, root) = runtime("incremental");
    rt.quick_fader(Some(60.0), Some(true)).unwrap();
    let (mut inc, mut full) = (Publisher::default(), Publisher::default());
    let sorted = |mut v: Vec<crate::bus::Publication>| {
        // Erasures come first in no particular order; the rest in topic order.
        let n = v.iter().take_while(|(_, b, r)| *r && b.is_empty()).count();
        v[..n].sort();
        // The stamps (`advertised_at`, crosspoints `at`) are wall-clock: compare the documents unstamped.
        v.into_iter()
            .map(|(t, b, r)| match trunk::parse_frame_doc(std::str::from_utf8(&b).unwrap_or("")).ok() {
                Some(d) if !b.is_empty() => (t, trunk::render_frame_doc(&unstamped(d)).into_bytes(), r),
                _ => (t, b, r),
            })
            .collect::<Vec<_>>()
    };
    fn unstamped(mut d: trunk::FrameDoc) -> trunk::FrameDoc {
        if let Some(Value::Object(m)) = d.device.as_mut() {
            m.remove("advertised_at");
        }
        if let Some(Value::Object(m)) = d.crosspoints.as_mut() {
            m.remove("at");
        }
        d
    }
    let (a, b) = (rt.state.frames[0].id.clone(), rt.state.frames[3].id.clone());
    let mut moved = 0usize;
    for i in 0..60 {
        rt.tick(1.0).unwrap();
        match i {
            12 => drop(command(&mut rt, serde_json::json!({"id": "i-1", "verb": "connect", "args": {"who": "X", "from": a, "to": b}}))),
            24 => drop(command(&mut rt, serde_json::json!({"id": "i-2", "verb": "release", "args": {"connection": "i-1"}}))),
            36 => {
                let t = trunk::frame_doc_topic(&a).unwrap().0;
                assert_eq!(inc.forget(&t), full.forget(&t));
            }
            48 => drop(rt.quick_fader(None, Some(false)).unwrap()),
            _ => {}
        }
        if i % 3 == 0 {
            let (x, y) = (sorted(inc.pass(&rt)), sorted(full.pass_full(&rt)));
            moved += x.len();
            assert_eq!(x.iter().map(|p| &p.0).collect::<Vec<_>>(), y.iter().map(|p| &p.0).collect::<Vec<_>>(), "pass {i}: the same topics");
            assert!(x == y, "pass {i}: the same documents");
            assert_eq!(inc.retained, full.retained, "pass {i}: the same held state");
        }
    }
    assert!(moved > 0, "the fader moved something");
    // Stopped and settled: nothing to say.
    for _ in 0..8 {
        rt.quick_fader(Some(0.0), Some(false)).unwrap();
        rt.tick(1.0).unwrap();
        inc.pass(&rt);
    }
    assert!(inc.pass(&rt).is_empty(), "an idle pass says nothing");
    let _ = std::fs::remove_dir_all(root);
}

/// ROAD-3469: the crosspoint lines built from the index (sync, check-in) are
/// the lines built by scanning the state, crosspoint for crosspoint.
#[test]
fn indexed_crosspoint_lines_match_the_scanned_ones() {
    use crate::crosspoints::{CrosspointLog, Lookup};
    use crate::sdk::wardbeck::Switch;
    let (mut rt, root) = runtime("lookup");
    rt.quick_fader(Some(60.0), Some(true)).unwrap();
    for _ in 0..30 {
        rt.tick(1.0).unwrap();
    }
    let (direct, indexed) = (Lookup::direct(&rt.state), Lookup::indexed(&rt.state));
    let xs = CrosspointLog::derive_in(&direct);
    assert!(!xs.is_empty(), "the fader closed crosspoints");
    assert_eq!(xs, CrosspointLog::derive_in(&indexed));
    assert_eq!(rt.crosspoints.derive_e2e_in(&direct), rt.crosspoints.derive_e2e_in(&indexed));
    for x in &xs {
        let (a, b) = (rt.crosspoints.wb_line_in(&direct, x, Switch::Close), rt.crosspoints.wb_line_in(&indexed, x, Switch::Close));
        assert_eq!(a.to_string(), b.to_string());
    }
    let _ = std::fs::remove_dir_all(root);
}

/// ROAD-3469: what one pass of the agent's loop costs, on the real shape and
/// seed, with the fader RUNNING (busy) and then STOPPED (idle). Warms a day up
/// first (APK_PASS_COST_WARM ticks of 250 ms at the fader's speed, default
/// 1200), then times APK_PASS_COST_N (default 40) loop iterations of each
/// (busy; drain = stopped with the clock still running, leases running out;
/// idle = stopped at speed 0):
/// tick (+ flush), the publish pass, the views pass. No sleeping: CPU time only.
///   cargo test --release -p apkaudio-trunk_caster -- --ignored --nocapture pass_cost
#[test]
#[ignore]
fn pass_cost_busy_and_idle() {
    let env = |k: &str, d: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let (warm_n, n) = (env("APK_PASS_COST_WARM", 1200), env("APK_PASS_COST_N", 40));
    let s = crate::Settings::from_ini(crate::CONFIG_INI).unwrap();
    let root = std::env::temp_dir().join(format!("apk-trunk-caster-cost-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    crate::seed::lay(&root).unwrap();
    let fader = root.join("TRUNK-SIMULATOR/fader.json");
    let mut f: Value = serde_json::from_str(&std::fs::read_to_string(&fader).unwrap()).unwrap();
    f["running"] = true.into();
    f["day"]["start_hour"] = 15.0.into();
    std::fs::write(&fader, f.to_string()).unwrap();
    let mut rt = Runtime::boot(crate::sdk::folders::Layout::new(&root), s.shape, "test".into(), "HQ".into()).unwrap();
    let mut publisher = Publisher::default();
    let mut views = crate::views::ViewPublisher::default();
    for i in 0..warm_n {
        rt.tick(0.25).unwrap();
        for p in Runtime::flush(rt.take_writes()) {
            let _ = std::fs::remove_file(p);
        }
        if i % 4 == 0 {
            publisher.pass(&rt);
        }
    }
    views.pass(&rt);
    let measure = |rt: &mut Runtime, publisher: &mut Publisher, views: &mut crate::views::ViewPublisher, label: &str| {
        let (mut tick, mut publish, mut view) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
        let mut msgs = 0usize;
        for _ in 0..n {
            let t = Instant::now();
            rt.tick(0.25).unwrap();
            for p in Runtime::flush(rt.take_writes()) {
                let _ = std::fs::remove_file(p);
            }
            tick += t.elapsed();
            let t = Instant::now();
            msgs += publisher.pass(rt).len();
            publish += t.elapsed();
            let t = Instant::now();
            msgs += views.pass(rt).len();
            view += t.elapsed();
        }
        let us = |d: Duration| d.as_secs_f64() * 1e6 / n as f64;
        println!(
            "{label:>5}: tick {:>9.0} µs   publish pass {:>9.0} µs   views pass {:>9.0} µs   ({} frames, {} connections, {} crosspoints, {:.1} msgs/iteration)",
            us(tick), us(publish), us(view), rt.state.frames.len(), rt.state.connections.len(), rt.crosspoints.current.len(), msgs as f64 / n as f64
        );
    };
    measure(&mut rt, &mut publisher, &mut views, "busy");
    rt.quick_fader(None, Some(false)).unwrap();
    // Let the stop settle (a fader change restates once).
    for _ in 0..8 {
        rt.tick(0.25).unwrap();
        let _ = Runtime::flush(rt.take_writes());
        publisher.pass(&rt);
        views.pass(&rt);
    }
    measure(&mut rt, &mut publisher, &mut views, "drain");
    // Stopped with the clock stopped too: nothing moves at all.
    rt.quick_fader(Some(0.0), Some(false)).unwrap();
    for _ in 0..8 {
        rt.tick(0.25).unwrap();
        let _ = Runtime::flush(rt.take_writes());
        publisher.pass(&rt);
        views.pass(&rt);
    }
    measure(&mut rt, &mut publisher, &mut views, "idle");
    // APK_PASS_COST_REALTIME_S: then run idle at the agent's own cadence (tick
    // 250 ms, publish 1 s, views 5 s, sleeping between) and report the CPU it
    // took, as `docker stats` would see it.
    let rt_s = env("APK_PASS_COST_REALTIME_S", 0);
    if rt_s > 0 {
        let cpu = || -> f64 {
            // utime + stime, fields 14 and 15 of /proc/self/stat, in clock ticks (100 Hz).
            let st = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
            let rest = st.rsplit(')').next().unwrap_or("");
            let f: Vec<&str> = rest.split_whitespace().collect();
            (f.get(11).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) + f.get(12).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0)) / 100.0
        };
        let (start, c0) = (Instant::now(), cpu());
        let (mut last, mut n) = (Instant::now(), 0u64);
        while start.elapsed() < Duration::from_secs(rt_s) {
            let now = Instant::now();
            rt.tick(now.duration_since(last).as_secs_f64()).unwrap();
            last = now;
            for p in Runtime::flush(rt.take_writes()) {
                let _ = std::fs::remove_file(p);
            }
            if n.is_multiple_of(4) {
                publisher.pass(&rt);
            }
            if n.is_multiple_of(20) {
                views.pass(&rt);
            }
            n += 1;
            let spent = now.elapsed();
            if spent < s.tick {
                std::thread::sleep(s.tick - spent);
            }
        }
        let wall = start.elapsed().as_secs_f64();
        println!("idle at the agent's cadence: {:.1}% of one core over {wall:.0} s", (cpu() - c0) / wall * 100.0);
    }
    if std::env::var("APK_PASS_COST_PARTS").is_ok() {
        let time = |label: &str, f: &mut dyn FnMut()| {
            let t = Instant::now();
            for _ in 0..n {
                f();
            }
            println!("  part {label:<22} {:>9.0} µs", t.elapsed().as_secs_f64() * 1e6 / n as f64);
        };
        time("advertisements", &mut || drop(rt.advertisements()));
        time("frame_docs", &mut || drop(Publisher::frame_docs(&rt)));
        time("other documents", &mut || drop(Publisher::other_documents(&rt)));
        time("documents", &mut || drop(Publisher::documents(&rt)));
        time("view documents", &mut || drop(crate::views::documents(&rt)));
        time("status_message", &mut || drop(rt.status_message()));
        time("report", &mut || drop(crate::report::markdown(&rt)));
        time("regions", &mut || drop(rt.regions()));
        time("phone_book", &mut || drop(rt.phone_book()));
        time("production_samples", &mut || drop(rt.production_samples()));
        time("globe_trends", &mut || drop(crate::views::globe_trends(&rt)));
        time("tap strips", &mut || drop(rt.tap_strips()));
        time("analyzer list", &mut || drop(crate::analyzer::list(&rt.layout)));
    }
    let _ = std::fs::remove_dir_all(root);
}
