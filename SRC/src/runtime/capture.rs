//! Capture START / STOP, and TRUNK-CROSS POINTS panel seeks.
//!
//! Part of `impl Runtime`; the struct and its fields live in `runtime.rs`.

use super::*;

impl Runtime {
    // ----------------------------------------------------------------------
    // Capture START / STOP
    // ----------------------------------------------------------------------

    pub fn start_capture(&mut self, note: &str) -> Capture {
        if let Some(c) = self.capture.take() {
            let _ = self.finish_capture(c);
        }
        let c = crate::analyzer::start(&self.fader, self.sim_time, &self.clock(), self.state.frames.len(), self.sites.sites.len(), note);
        let _ = fs::create_dir_all(self.layout.captures_dir());
        self.note(format!("capture START {} at {} UTC{}", c.id, self.clock(), if note.is_empty() { String::new() } else { format!(": {note}") }));
        self.pref("capture-start", None, serde_json::json!({ "id": c.id, "note": note, "clock": self.clock() }));
        self.capture = Some(c.clone());
        self.dirty = true;
        c
    }

    pub fn stop_capture(&mut self) -> Option<Capture> {
        let c = self.capture.take()?;
        self.finish_capture(c)
    }

    pub(super) fn finish_capture(&mut self, mut c: Capture) -> Option<Capture> {
        crate::analyzer::finish(&mut c, self.sim_time);
        let path = crate::analyzer::path_for(&self.layout, &c.id);
        if let Err(e) = util::write_json(&path, &c) {
            self.note(format!("capture {} could not be written: {e}", c.id));
        }
        self.note(format!(
            "capture STOP {}: {} samples over {} of simulated time, {} granted, {} denied, peak {} live; {} hourly, {} half-hour, {} quarter-hour check-ins",
            c.id,
            c.summary.samples,
            util::dur(c.summary.duration_sim_seconds as u64),
            c.summary.granted,
            c.summary.denied,
            c.summary.peak_live,
            c.buckets.hour.len(),
            c.buckets.half_hour.len(),
            c.buckets.quarter_hour.len()
        ));
        self.pref("capture-stop", None, serde_json::json!({ "id": c.id, "samples": c.summary.samples }));
        self.dirty = true;
        Some(c)
    }

    /// The phone book: everyone who has called, where their name is on a
    /// panel right now, how often they call and when they were last seen.
    pub fn phone_book(&self) -> Vec<PhoneBookEntry> {
        let st = &self.state;
        let mut book: BTreeMap<String, PhoneBookEntry> = BTreeMap::new();
        fn entry<'a>(book: &'a mut BTreeMap<String, PhoneBookEntry>, who: &str) -> &'a mut PhoneBookEntry {
            book.entry(who.to_string()).or_insert_with(|| PhoneBookEntry {
                who: who.to_string(),
                label: Label::new(who),
                panels: Vec::new(),
                sites: Vec::new(),
                calls: 0,
                live_now: 0,
                last_seen: None,
                last_called: None,
                badge: None,
            })
        }
        let frames = st.frame_index();
        for (key, name) in &st.port_names {
            let e = entry(&mut book, name);
            e.panels.push(key.clone());
            if let Some(frame) = key.split(':').next()
                && let Some(f) = frames.get(frame) {
                    if !f.site.is_empty() && !e.sites.contains(&f.site) {
                        e.sites.push(f.site.clone());
                    }
                    if e.badge.is_none() {
                        e.badge = f.badge.clone();
                    }
                }
            if let Some(l) = st.port_labels.get(key) {
                e.label = l.clone();
            }
        }
        for c in &st.connections {
            let e = entry(&mut book, &c.who);
            e.live_now += 1;
            e.last_called = Some(format!("{}:{}", c.to_frame, user_port(c.to_port)));
        }
        for r in &self.recent_records {
            let e = entry(&mut book, &r.who);
            e.calls += 1;
            if e.last_seen.as_deref().is_none_or(|s| s < r.when.as_str()) {
                e.last_seen = Some(r.when.clone());
                e.last_called = Some(r.whom.clone());
            }
        }
        let mut v: Vec<PhoneBookEntry> = book.into_values().collect();
        v.sort_by(|a, b| b.live_now.cmp(&a.live_now).then(b.last_seen.cmp(&a.last_seen)).then(a.who.cmp(&b.who)));
        v
    }

    // ----------------------------------------------------------------------
    // TRUNK-CROSS POINTS: panel seeks
    // ----------------------------------------------------------------------

    pub fn make_offer(&mut self, mut seek: PanelSeek) -> PanelOffer {
        let id = match seek.id.clone() {
            Some(id) if !id.trim().is_empty() => id,
            _ => {
                self.req_counter += 1;
                format!("http-seek-{}-{:04}", util::now_unix(), self.req_counter)
            }
        };
        seek.id = Some(id.clone());
        let allowed = self.state.allowed_trunks(&seek.from, &seek.panel_frame, 12);
        PanelOffer { wire_version: WIRE_VERSION, seek, seek_id: id, offered_at: util::now_iso(), allowed_trunks: allowed }
    }

    /// Seek arriving over HTTP: advertised alongside the file-based ones.
    pub fn seek_http(&mut self, seek: PanelSeek) -> PanelOffer {
        let offer = self.make_offer(seek);
        self.offers.retain(|o| o.seek_id != offer.seek_id);
        self.offers.push(offer.clone());
        if self.offers.len() > 50 {
            let n = self.offers.len() - 50;
            self.offers.drain(..n);
        }
        let _ = self.write_seeking();
        self.dirty = true;
        offer
    }

    pub(super) fn write_seeking(&self) -> io::Result<()> {
        util::write_json(&self.layout.seeking_json(), &self.offers)
    }
}
