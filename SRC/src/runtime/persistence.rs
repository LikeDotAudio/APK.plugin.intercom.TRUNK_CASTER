//! Persistence and pages.
//!
//! Part of `impl Runtime`; the struct and its fields live in `runtime.rs`.

use super::*;

impl Runtime {
    // ----------------------------------------------------------------------
    // Persistence and pages
    // ----------------------------------------------------------------------

    /// Write everything that changed: state, advertisements, crosspoints,
    /// and (at most every ten seconds; the live pages refresh themselves
    /// from the server) the static HTML pages in every folder.
    pub fn persist(&mut self) -> io::Result<()> {
        self.state.updated_at = util::now_iso();
        let state_path = self.layout.usage_state();
        let state_text = serde_json::to_string_pretty(&self.state).map_err(io::Error::other)?;
        self.queue_text(state_path, state_text);
        let lines = self.crosspoints.sync(&self.state, Some(self.sim_time))?;
        self.push_lines(&lines);
        self.write_advertisements()?;
        if self.last_pages.elapsed() >= Duration::from_secs(10) {
            self.render_pages();
            self.last_pages = Instant::now();
            if self.trends.dirty {
                let text = serde_json::to_string(&self.trends).unwrap_or_default();
                self.queue_text(self.layout.trends_json(), text);
                self.trends.dirty = false;
            }
        }
        if self.bookings.dirty {
            self.bookings.clock_at_save = Some(self.clock_abs());
            let text = serde_json::to_string_pretty(&self.bookings).unwrap_or_default();
            self.queue_text(self.layout.bookings_json(), text);
            self.bookings.dirty = false;
        }
        self.dirty = false;
        self.last_persist = Instant::now();
        Ok(())
    }

    /// Final flush on shutdown or a bounded run: pages too.
    pub fn persist_all(&mut self) -> io::Result<()> {
        self.last_pages = Instant::now() - Duration::from_secs(60);
        self.persist()
    }

    pub(super) fn advertisement_of(&self, f: &Frame, now_unix: u64, now_iso: &str) -> Frame {
        let mut f = f.clone();
        f.caster_status = self.state.caster_ads(&f.id);
        f.free_casters = self.state.free_casters(&f.id);
        f.port_names = self.state.port_names_of(&f.id);
        f.port_labels = self.state.labels_of(&f.id);
        f.live_ports = self.state.live_ports_of(&f.id);
        f.last_connection = self.state.last_activity.get(&f.id).cloned();
        f.seconds_since_last_connection = self.state.seconds_since_last(&f.id, now_unix);
        f.endpoint = Some(self.endpoint.clone());
        f.advertised_at = now_iso.to_string();
        f
    }

    /// `advertisement_of` from parts indexed once for every frame (`State::ad_parts`).
    pub(super) fn advertisement_with(&self, f: &Frame, parts: Option<&crate::routing::AdParts>, now_unix: u64, now_iso: &str) -> Frame {
        let Some(p) = parts else { return self.advertisement_of(f, now_unix, now_iso) };
        let mut f = f.clone();
        f.caster_status = p.caster_ads.clone();
        f.free_casters = p.free_casters;
        f.port_names = p.port_names.clone();
        f.port_labels = p.port_labels.clone();
        f.live_ports = p.live_ports.clone();
        f.last_connection = self.state.last_activity.get(&f.id).cloned();
        f.seconds_since_last_connection =
            if p.connected { Some(0) } else { f.last_connection.as_ref().map(|a| now_unix.saturating_sub(a.unix)) };
        f.endpoint = Some(self.endpoint.clone());
        f.advertised_at = now_iso.to_string();
        f
    }

    /// One JSON per frame in TRUNK-ADVERTISEMENT; only rewritten when
    /// something about the frame changed.
    pub fn write_advertisements(&mut self) -> io::Result<()> {
        let dir = self.layout.advertisement();
        let now = util::now_unix();
        let now_iso = util::iso(now);
        let mut changed: Vec<(String, Frame)> = Vec::new();
        {
            let parts = self.state.ad_parts(None);
            let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for f in &self.state.frames {
                let p = parts.get(f.id.as_str());
                let last = self.state.last_activity.get(&f.id);
                // The key straight from the parts: the whole advertisement is built only when it moved.
                let key = match p {
                    Some(p) => serde_json::to_string(&(&p.caster_ads, &p.port_names, &p.live_ports, last)),
                    None => {
                        let ad = self.advertisement_of(f, now, &now_iso);
                        serde_json::to_string(&(&ad.caster_status, &ad.port_names, &ad.live_ports, &ad.last_connection))
                    }
                }
                .unwrap_or_default();
                if self.advertised.get(&f.id) == Some(&key) || !seen.insert(f.id.as_str()) {
                    continue;
                }
                changed.push((key, self.advertisement_with(f, p, now, &now_iso)));
            }
        }
        let written = changed.len();
        for (key, ad) in changed {
            self.queue_json(dir.join(format!("{}.json", ad.id)), &ad);
            self.advertised.insert(ad.id.clone(), key);
        }
        if written > 0
            && let Ok(rd) = fs::read_dir(&dir) {
                for e in rd.filter_map(Result::ok) {
                    let p = e.path();
                    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    if p.extension().is_some_and(|x| x == "json") && self.state.frame(&stem).is_none() {
                        let _ = fs::remove_file(&p);
                    }
                }
            }
        Ok(())
    }

    /// Queue the relay snapshot and the regions for writing (the pages
    /// are soft apps on the bus now; nothing is rendered here).
    pub fn render_pages(&mut self) {
        let relay = crate::relay::snapshot(self);
        self.queue_json(self.layout.relay_state(), &relay);
        let regions = self.regions();
        self.queue_json(self.layout.regions_json(), &regions);
    }

    pub fn status(&self) -> Status {
        Status {
            wire_version: WIRE_VERSION,
            root: self.layout.root.clone(),
            endpoint: self.endpoint.clone(),
            shape: self.shape,
            protocols: self.repertoire.protocols.len(),
            frames: self.state.frames.len(),
            trunks: self.state.trunks.len(),
            connections: self.state.connections.len(),
            sim_time: self.sim_time,
            fader: self.fader.clone(),
            updated_at: util::now_iso(),
            remote_frames: self.remotes.frames.len(),
            remotes_connected: self.remotes.frames.values().filter(|r| r.connected).count(),
            wb_endpoint: self.wb_endpoint.clone(),
            sites: self.sites.sites.len(),
            clock: self.clock(),
            blackout: self.blackout_active,
            muted: self.state.connections.iter().filter(|c| c.muted).count(),
            capturing: self.capture.as_ref().map(|c| c.id.clone()),
            mqtt: self.hub.mqtt_stats(),
        }
    }

    /// Live calls touching each continent (a call counts for both ends).
    pub fn calls_per_continent(&self) -> BTreeMap<String, usize> {
        let frames = self.state.frame_index();
        let mut m: BTreeMap<String, usize> = BTreeMap::new();
        for c in &self.state.connections {
            let a = frames.get(c.from_frame.as_str()).and_then(|f| f.continent.clone()).unwrap_or_else(|| "Other".into());
            let b = frames.get(c.to_frame.as_str()).and_then(|f| f.continent.clone()).unwrap_or_else(|| "Other".into());
            *m.entry(a.clone()).or_default() += 1;
            if b != a {
                *m.entry(b).or_default() += 1;
            }
        }
        m
    }

    /// Calls between continents, for the totals beside the globe and the
    /// Overlord's submarine-cable view: (from, to, ocean) -> count. Calls
    /// that do not leave their continent are counted under their own name.
    pub fn continent_totals(&self) -> Vec<serde_json::Value> {
        let frames = self.state.frame_index();
        let mut m: BTreeMap<(String, String), (usize, usize)> = BTreeMap::new();
        for c in &self.state.connections {
            let a = frames.get(c.from_frame.as_str()).and_then(|f| f.continent.clone()).unwrap_or_else(|| "Other".into());
            let b = frames.get(c.to_frame.as_str()).and_then(|f| f.continent.clone()).unwrap_or_else(|| "Other".into());
            let key = if a <= b { (a, b) } else { (b, a) };
            let e = m.entry(key).or_default();
            e.0 += 1;
            if c.muted {
                e.1 += 1;
            }
        }
        m.into_iter()
            .map(|((a, b), (calls, muted))| {
                serde_json::json!({
                    "from": a, "to": b, "ocean": ocean_between(&a, &b), "calls": calls, "muted": muted,
                    "crossing": a != b,
                })
            })
            .collect()
    }

    /// The discovery tree: Global → continent → country → site (province,
    /// state, city, capital) → device, with stats at every level.
    pub fn tree(&self) -> serde_json::Value {
        use std::collections::BTreeMap as M;
        let st = &self.state;
        let utc = self.time_of_day();
        let now = util::now_unix();
        // frame -> (live calls, parked)
        let mut per_frame: M<&str, (usize, usize)> = M::new();
        for c in &st.connections {
            for f in [&c.from_frame, &c.to_frame] {
                let e = per_frame.entry(f.as_str()).or_default();
                e.0 += 1;
                if c.muted {
                    e.1 += 1;
                }
            }
        }
        let site_meta: M<&str, &Site> = self.sites.sites.iter().map(|s| (s.name.as_str(), s)).collect();
        // continent -> country -> site -> frames
        let mut tree: M<String, M<String, M<String, Vec<&Frame>>>> = M::new();
        for f in &st.frames {
            let cont = f.continent.clone().unwrap_or_else(|| if f.protocol == crate::relay::PROTOCOL { "This computer".into() } else { "Other".into() });
            let country = f.country.clone().unwrap_or_else(|| self.site.clone());
            let site = if f.site.is_empty() { self.site.clone() } else { f.site.clone() };
            tree.entry(cont).or_default().entry(country).or_default().entry(site).or_default().push(f);
        }
        let dev = |f: &Frame| {
            let (calls, parked) = per_frame.get(f.id.as_str()).copied().unwrap_or((0, 0));
            serde_json::json!({
                "id": f.id, "protocol": f.protocol_name, "badge": f.badge, "ports": f.user_ports, "casters": f.casters,
                "free_casters": st.free_casters(&f.id), "calls": calls, "parked": parked,
                "panels_live": st.live_ports_of(&f.id).len(), "since": st.seconds_since_last(&f.id, now),
                "sim": self.remotes.frames.get(&f.id).map(|r| r.connected),
            })
        };
        let sum = |devs: &[serde_json::Value], key: &str| -> u64 { devs.iter().map(|d| d[key].as_u64().unwrap_or(0)).sum() };
        let mut continents = Vec::new();
        for (cont, countries) in tree {
            let mut cvec = Vec::new();
            let mut c_devs: Vec<serde_json::Value> = Vec::new();
            for (country, sites) in countries {
                let mut svec = Vec::new();
                let mut k_devs: Vec<serde_json::Value> = Vec::new();
                for (site, frames) in sites {
                    let devs: Vec<serde_json::Value> = frames.iter().map(|f| dev(f)).collect();
                    let meta = site_meta.get(site.as_str());
                    let local = meta.map(|s| DaySchedule::local_tod(utc, s.lon));
                    svec.push(serde_json::json!({
                        "site": site, "tier": meta.map(|s| serde_json::to_value(s.tier).unwrap_or_default()),
                        "lat": meta.map(|s| s.lat), "lon": meta.map(|s| s.lon),
                        "local_clock": local.map(|l| { let l = l as u64; format!("{:02}:{:02}", l / 3600, (l % 3600) / 60) }),
                        "load": local.map(|l| self.fader.day.multiplier(l)),
                        "frames": devs.len(), "calls": sum(&devs, "calls"), "parked": sum(&devs, "parked"), "panels_live": sum(&devs, "panels_live"),
                        "devices": devs,
                    }));
                    k_devs.extend(frames.iter().map(|f| dev(f)));
                }
                cvec.push(serde_json::json!({
                    "country": country, "sites": svec.len(), "frames": k_devs.len(), "calls": sum(&k_devs, "calls"), "parked": sum(&k_devs, "parked"), "panels_live": sum(&k_devs, "panels_live"),
                    "children": svec,
                }));
                c_devs.extend(k_devs);
            }
            continents.push(serde_json::json!({
                "continent": cont, "countries": cvec.len(), "frames": c_devs.len(), "calls": sum(&c_devs, "calls"), "parked": sum(&c_devs, "parked"), "panels_live": sum(&c_devs, "panels_live"),
                "children": cvec,
            }));
        }
        serde_json::json!({
            "global": { "sites": self.sites.sites.len(), "frames": st.frames.len(), "calls": st.connections.len(), "parked": st.connections.iter().filter(|c| c.muted).count(), "trunks": st.trunks.len(), "clock": self.clock() },
            "continents": continents,
        })
    }

    /// One device, centred: its own lines, trunks, labels, lease and the
    /// timeline of what happened to it (from the records we keep).
    pub fn device(&self, id: &str) -> Option<serde_json::Value> {
        let st = &self.state;
        let f = st.frame(id)?;
        let now = util::now_unix();
        let lease = self.fader.lease_seconds;
        let lines: Vec<serde_json::Value> = st
            .connections
            .iter()
            .filter(|c| c.from_frame == id || c.to_frame == id || c.hops.iter().any(|h| h.from == id || h.to == id))
            .map(|c| {
                let role = if c.from_frame == id { "from" } else if c.to_frame == id { "to" } else { "via" };
                let left = c.lease_left(self.sim_time, lease);
                serde_json::json!({
                    "id": c.id, "who": c.who, "role": role, "from": c.from_frame, "to": c.to_frame, "why": c.why,
                    "kind": kind_str_pub(c.kind), "muted": c.muted, "left": left, "state": if c.muted { "parked" } else if left <= 0.0 { "red" } else { "green" },
                    "connected_for": c.connected_for(now), "gpio": c.gpio_sent, "gain": st.path_gain_db(c), "reconnects": c.reconnects,
                })
            })
            .collect();
        let trunks: Vec<serde_json::Value> = st
            .trunks
            .iter()
            .filter(|t| t.touches(id))
            .map(|t| serde_json::json!({ "id": t.id, "caster": t.caster_on(id), "peer": t.peer_of(id), "used": t.used(), "capacity": t.capacity, "gain": if t.a_frame == id { t.gain_a_db } else { t.gain_b_db }, "since": t.created_at }))
            .collect();
        // The device's own timeline: every record that touched it, newest first.
        let events: Vec<serde_json::Value> = self
            .recent_records
            .iter()
            .filter(|r| r.from.starts_with(&format!("{id}:")) || r.whom.starts_with(&format!("{id}:")) || r.from == id || r.whom == id || r.how.as_ref().is_some_and(|h| h.via.iter().any(|v| v == id)))
            .take(60)
            .map(|r| serde_json::json!({ "when": r.when, "who": r.who, "from": r.from, "whom": r.whom, "why": r.why, "status": r.status, "lasted": r.connected_seconds, "via": r.how.as_ref().map(|h| h.via.clone()) }))
            .collect();
        let site = self.sites.sites.iter().find(|s| s.name == f.site);
        let local = site.map(|s| DaySchedule::local_tod(self.time_of_day(), s.lon));
        Some(serde_json::json!({
            "frame": self.advertisement_of(f, now, &util::iso(now)),
            "site": site, "local_clock": local.map(|l| { let l = l as u64; format!("{:02}:{:02}:{:02}", l / 3600, (l % 3600) / 60, l % 60) }),
            "load": local.map(|l| self.fader.day.multiplier(l)),
            "lines": lines, "trunks": trunks, "events": events,
            "labels": st.labels_of(id), "last": st.last_activity.get(id),
            "remote": self.remotes.frames.get(id),
        }))
    }

    /// Every line with its lease: green time left, red when it may be dead.
    pub fn lines(&self) -> Vec<serde_json::Value> {
        let lease = self.fader.lease_seconds;
        let frames = self.state.frame_index();
        let mut v: Vec<serde_json::Value> = self
            .state
            .connections
            .iter()
            .map(|c| {
                let left = c.lease_left(self.sim_time, lease);
                let fa = frames.get(c.from_frame.as_str()).copied();
                let fb = frames.get(c.to_frame.as_str()).copied();
                serde_json::json!({
                    "id": c.id, "who": c.who, "from": c.from_frame, "to": c.to_frame,
                    "from_site": fa.map(|f| f.site.clone()), "to_site": fb.map(|f| f.site.clone()),
                    "from_continent": fa.and_then(|f| f.continent.clone()), "to_continent": fb.and_then(|f| f.continent.clone()),
                    "badge": fa.and_then(|f| f.badge.clone()),
                    "left": left, "lease": lease, "state": if c.muted { "parked" } else if left <= 0.0 { "red" } else { "green" },
                    "muted": c.muted, "reconnects": c.reconnects, "kind": kind_str_pub(c.kind),
                })
            })
            .collect();
        v.sort_by(|a, b| a["left"].as_f64().partial_cmp(&b["left"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
        v
    }

    /// Remote frames, sorted by frame id.
    pub fn remote_list(&self) -> Vec<RemoteFrame> {
        let mut v: Vec<RemoteFrame> = self.remotes.frames.values().cloned().collect();
        v.sort_by(|a, b| a.frame.cmp(&b.frame));
        v
    }

    /// Current advertisements as the SDK sees them.
    pub fn advertisements(&self) -> Vec<Frame> {
        self.advertisements_for(None)
    }

    /// The advertisements of `only` these frames (all of them for None), in frame order.
    pub fn advertisements_for(&self, only: Option<&std::collections::HashSet<String>>) -> Vec<Frame> {
        let now = util::now_unix();
        let now_iso = util::iso(now);
        let parts = self.state.ad_parts(only);
        self.state
            .frames
            .iter()
            .filter(|f| only.is_none_or(|o| o.contains(&f.id)))
            .map(|f| self.advertisement_with(f, parts.get(f.id.as_str()), now, &now_iso))
            .collect()
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }
}
