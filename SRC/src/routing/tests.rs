//! Routing tests (moved out of routing.rs).

use super::*;
use crate::sdk::{Family, Protocol};

fn fleet(per: usize, casters: usize, channels: usize) -> (Vec<Frame>, Shape) {
    let shape = Shape { frames_per_protocol: per, user_ports: 56, casters_per_frame: casters, channels_per_trunk: channels };
    let proto = Protocol {
        id: "p0".into(),
        name: "P0".into(),
        family: Family::Other,
        implementations: vec![],
        documents: vec![],
        digest: Default::default(),
    };
    let frames = (1..=per)
        .map(|i| crate::frame::new_frame(&proto, crate::frame::frame_id(&proto.id, i), shape.user_ports, shape.casters_per_frame, &shape, None))
        .collect();
    (frames, shape)
}

fn ask<'a>(id: &'a str, from: &'a str, to: &'a str) -> RouteAsk<'a> {
    RouteAsk { id, who: "t", from, to, origin: "test", ..RouteAsk::default() }
}

fn go(st: &mut State, id: &str, from: &str, to: &str) -> Result<Connection, String> {
    st.route(ask(id, from, to))
}

#[test]
fn direct_then_deny_when_casters_exhausted() {
    let (frames, shape) = fleet(3, 1, 1);
    let mut st = State::new(frames, shape);
    let c1 = go(&mut st, "c1", "p0-01", "p0-02").unwrap();
    assert_eq!(c1.kind, RouteKind::Direct);
    assert_eq!((c1.from_port, c1.to_port), (0, 0));
    assert!(go(&mut st, "c2", "p0-01", "p0-02").unwrap_err().contains("no capacity"));
    assert!(go(&mut st, "c3", "p0-03", "p0-01").is_err());
    assert!(st.crosscheck().failures.is_empty());
    assert_eq!(st.counters.denied, 2);
}

#[test]
fn via_when_direct_saturated() {
    let (frames, shape) = fleet(3, 2, 2);
    let mut st = State::new(frames, shape);
    go(&mut st, "x1", "p0-01", "p0-03").unwrap();
    go(&mut st, "x2", "p0-03", "p0-02").unwrap();
    assert_eq!(go(&mut st, "x3", "p0-01", "p0-02").unwrap().kind, RouteKind::Direct);
    assert_eq!(go(&mut st, "x4", "p0-01", "p0-02").unwrap().kind, RouteKind::Direct);
    // Direct trunk full, no casters left on 01 -> via 03 over existing trunks.
    let v = go(&mut st, "x5", "p0-01", "p0-02").unwrap();
    assert_eq!(v.kind, RouteKind::Via);
    assert_eq!(v.via_frames(), vec!["p0-03"]);
    let cc = st.crosscheck();
    assert!(cc.failures.is_empty(), "{:?}", cc.failures);
    assert_eq!(cc.ok, 5);
    // User ports were handed out sequentially on p0-01: x1, x3, x4, x5.
    assert_eq!(v.from_port, 3);
}

#[test]
#[ignore]
fn bench_via_index() {
    let (frames, shape) = fleet(710, 8, 8);
    let ids: Vec<String> = frames.iter().map(|f| f.id.clone()).collect();
    let mut st = State::new(frames, shape);
    for i in 0..3000 {
        let _ = go(&mut st, &format!("b{i}"), &ids[(i * 7919) % 710], &ids[(i * 104729 + 3) % 710]);
    }
    eprintln!("{} trunks {} conns", st.trunks.len(), st.connections.len());
    let t = std::time::Instant::now();
    for _ in 0..200 {
        std::hint::black_box(st.via_index());
    }
    eprintln!("via_index {:?} each", t.elapsed() / 200);
    let t = std::time::Instant::now();
    for _ in 0..200 {
        std::hint::black_box(st.free_casters(&ids[5]));
    }
    eprintln!("free_casters {:?} each", t.elapsed() / 200);
}

#[test]
fn indexed_via_search_matches_exhaustive() {
    // Fill a small fleet with random calls so trunks, full trunks and
    // spent casters are all mixed, checking the search at every step.
    for (per, casters, channels) in [(9, 3, 2), (10, 2, 1), (8, 4, 3), (12, 1, 2)] {
    let (frames, shape) = fleet(per, casters, channels);
    let ids: Vec<String> = frames.iter().map(|f| f.id.clone()).collect();
    let mut st = State::new(frames, shape);
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let key = |ps: Vec<Plan>| ps.into_iter().map(|p| p.steps).collect::<Vec<_>>();
    for i in 0..400 {
        let (a, b) = (next(ids.len()), next(ids.len()));
        if a == b {
            continue;
        }
        let (from, to) = (ids[a].as_str(), ids[b].as_str());
        for hops in [1, 2] {
            for limit in [1, 4] {
                assert_eq!(key(st.via_plans(from, to, hops, limit)), key(st.via_plans_naive(from, to, hops, limit)), "fleet {per}x{casters}x{channels} call {i} {from}->{to} via {hops} limit {limit}");
            }
        }
        let _ = go(&mut st, &format!("r{i}"), from, to);
    }
    assert!(st.counters.denied > 0, "{:?}", st.counters);
    }
}

#[test]
fn allowed_trunks_lists_direct_then_via() {
    let (frames, shape) = fleet(3, 2, 2);
    let mut st = State::new(frames, shape);
    go(&mut st, "x1", "p0-01", "p0-03").unwrap();
    let a = st.allowed_trunks("p0-01", "p0-02", 5);
    assert_eq!(a[0].kind, RouteKind::Direct);
    assert_eq!(a[0].new_trunks_needed, 1);
    assert!(a.iter().any(|t| t.kind == RouteKind::Via && t.path == vec!["p0-01", "p0-03", "p0-02"]));
}

#[test]
fn expiry_parks_then_sweep_releases() {
    let (frames, shape) = fleet(2, 8, 8);
    let mut st = State::new(frames, shape);
    st.route(RouteAsk { expires_at_sim: Some(10.0), ..ask("s1", "p0-01", "p0-02") }).unwrap();
    st.route(RouteAsk { expires_at_sim: Some(20.0), ..ask("s2", "p0-01", "p0-02") }).unwrap();
    assert_eq!(st.trunks.len(), 1);
    // Hold ran out: parked (muted), still connected.
    assert_eq!(st.expire(10.0), vec!["s1".to_string()]);
    assert!(st.connection("s1").unwrap().muted);
    assert_eq!(st.connections.len(), 2);
    // Same frames call again before the sweep: picked up, not re-trunked.
    assert_eq!(st.find_parked("p0-02", "p0-01").as_deref(), Some("s1"));
    let c = st.unmute("s1", "Sam", 12.0, Some(100.0)).unwrap();
    assert!(!c.muted && c.reconnects == 1 && c.who == "Sam");
    // Park s2, sweep what was parked before t=30: s2 goes, s1 stays.
    st.expire(25.0);
    let gone = st.sweep(30.0);
    assert_eq!(gone.len(), 1);
    assert_eq!(gone[0].id, "s2");
    assert_eq!(st.connections.len(), 1);
    // Lease: green at 12+100, red after 900s without use; red is held then reclaimed.
    assert!(st.connection("s1").unwrap().lease_left(100.0, 900.0) > 0.0);
    assert_eq!(st.red_lines(1000.0, 900.0), vec!["s1".to_string()]);
    assert_eq!(st.hold_red(1000.0, 900.0), vec!["s1".to_string()]);
    assert!(st.reclaim_for("p0-01", "p0-02", 1000.0, 900.0).is_some());
    assert!(st.trunks.is_empty());
    assert_eq!(st.free_casters("p0-01"), 8);
}

#[test]
fn explicit_busy_port_is_denied() {
    let (frames, shape) = fleet(2, 8, 8);
    let mut st = State::new(frames, shape);
    st.route(RouteAsk { from_port: Some(5), ..ask("a", "p0-01", "p0-02") }).unwrap();
    let e = st.route(RouteAsk { from_port: Some(5), ..ask("b", "p0-01", "p0-02") }).unwrap_err();
    assert!(e.contains("busy"));
}

#[test]
fn renames_and_last_activity() {
    let (frames, shape) = fleet(2, 8, 8);
    let mut st = State::new(frames, shape);
    assert!(st.rename_port("p0-01", 0, "Andrey").is_none());
    assert_eq!(st.rename_port("p0-01", 0, "Sam").as_deref(), Some("Andrey"));
    assert_eq!(st.port_name("p0-01", 0), Some("Sam"));
    assert_eq!(st.port_names_of("p0-01").get("U00").map(String::as_str), Some("Sam"));
    assert!(st.seconds_since_last("p0-02", 100).is_none());
    st.route(RouteAsk { who: "Andrey", sim_now: 5.0, ..ask("c", "p0-01", "p0-02") }).unwrap();
    assert_eq!(st.seconds_since_last("p0-02", util::now_unix() + 50), Some(0));
    st.release("c");
    assert!(st.seconds_since_last("p0-02", util::now_unix() + 50).unwrap() >= 50);
    assert_eq!(st.last_activity["p0-02"].who, "Andrey");
}

#[test]
fn labels_and_gains() {
    let (frames, shape) = fleet(3, 2, 2);
    let mut st = State::new(frames, shape);
    st.rename_port("p0-01", 0, "🎙️ Andrey Kuzub");
    let l = st.label_of("p0-01", 0).unwrap();
    assert_eq!(l.l6, "🎙️ Andr");
    assert!(l.over8);
    let c = go(&mut st, "c1", "p0-01", "p0-02").unwrap();
    assert_eq!(st.path_gain_db(&c), 0.0);
    let trunk = c.hops[0].trunk.clone();
    assert_eq!(st.set_trunk_gain(&trunk, "a", -3.0).unwrap(), 0.0);
    st.set_trunk_gain(&trunk, "b", 1.5).unwrap();
    st.set_hop_gain("c1", 0, 2.0).unwrap();
    let c = st.connection("c1").unwrap().clone();
    assert!((st.path_gain_db(&c) - 0.5).abs() < 1e-9);
    assert!(st.set_hop_gain("c1", 3, 0.0).is_err());
    assert!(st.set_trunk_gain(&trunk, "x", 0.0).is_err());
}
