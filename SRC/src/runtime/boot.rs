//! Boot (discover the repertoire, read or seed every folder's settings) and the deferred file writes.
//!
//! Part of `impl Runtime`; the struct and its fields live in `runtime.rs`.

use super::*;

impl Runtime {
    pub fn boot(layout: Layout, shape: Shape, endpoint: String, site: String) -> io::Result<Runtime> {
        let repertoire = discover::discover(&layout)?;
        let relay = crate::relay::load_config(&layout)?;
        let sites: Sites = match util::read_json(&layout.sites()) {
            Ok(s) => s,
            Err(_) => {
                let s = Sites::default();
                util::write_json(&layout.sites(), &s)?;
                s
            }
        };
        let globe: GlobeConfig = match util::read_json(&layout.globe_config()) {
            Ok(g) => g,
            Err(_) => {
                let g = GlobeConfig::default();
                util::write_json(&layout.globe_config(), &g)?;
                g
            }
        };
        let mut frames = frame::fleet(&repertoire, &shape, Some(&endpoint), &sites, &site);
        let mut relay_frames = crate::relay::frames(&relay, &shape, &endpoint);
        for f in &mut relay_frames {
            f.site = site.clone();
        }
        frames.extend(relay_frames);
        let mut state = State::load_or_new(&layout.usage_state(), frames, shape);
        for m in &relay.matrices {
            for (port, name) in &m.port_names {
                if let Some(idx) = port.strip_prefix('U').and_then(|n| n.parse::<usize>().ok())
                    && state.port_name(&m.id, idx).is_none() {
                        state.rename_port(&m.id, idx, name);
                    }
            }
        }
        let crosspoints = CrosspointLog::load(&layout, &site);
        // TRUNK_VOICES_DIR: the voices churn (a WAV per frame, rewritten as
        // its calls change), so Docker keeps them on a volume of their own
        // rather than in a synced project folder.
        let voices_dir = std::env::var_os("TRUNK_VOICES_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| layout.usage().join("voices"));
        let fader: Fader = util::read_json(&layout.fader()).unwrap_or_default();
        let timeline: Timeline = util::read_json(&layout.timeline()).unwrap_or_default();
        let sim_time = timeline.samples.last().map(|s| s.sim_time).unwrap_or(0.0);
        let policy: VendorPolicy = util::read_json(&layout.vendor_policy()).unwrap_or_default();

        // Only the newest records are read; the rest stay on disk untouched.
        let recent_records: VecDeque<UserRecord> = users::recent(&layout.users(), RECENT_RECORDS).into_iter().collect();
        let sim_on_disk: VecDeque<String> = users::sim_ids_on_disk(&layout.users()).into_iter().collect();

        let seed = fader.seed;
        let fader = Self::sane(fader);
        let recorder = crate::recorder::Recorder::start(&layout, &fader, &state.counters, sim_time, state.frames.len(), sites.sites.len(), "boot");
        // Anchor the simulated clock: a requested hour, or the wall clock's time of day.
        let day_start_secs = if fader.day.start_hour < 0.0 {
            (util::now_unix() % 86_400) as f64 - sim_time
        } else {
            fader.day.start_hour * 3600.0 - sim_time
        };
        let trends = crate::trends::Trends::load(&layout.trends_json());
        let bookings = crate::bookings::Bookings::load(&layout.bookings_json());
        let mut rt = Runtime {
            layout,
            shape,
            site,
            endpoint,
            repertoire,
            relay,
            sites,
            globe,
            recent_prefs: VecDeque::new(),
            pref_seq: 0,
            state,
            recent_labels: VecDeque::new(),
            recent_relay_events: VecDeque::new(),
            recent_gains: VecDeque::new(),
            voices: std::sync::Arc::new(std::sync::Mutex::new(crate::voices::Voices::new(voices_dir))),
            label_seq: 0,
            relay_seq: 0,
            gain_seq: 0,
            crosspoints,
            policy,
            fader,
            sim_time,
            timeline,
            last_crosscheck: CrossCheck::default(),
            crosschecks_ok: 0,
            crosschecks_failed: 0,
            started_at: util::now_iso(),
            bad_requests: Vec::new(),
            offers: Vec::new(),
            recent_records,
            recent_gpio: VecDeque::new(),
            recent_renames: VecDeque::new(),
            log: VecDeque::new(),
            hub: crate::wb::Hub::default(),
            remotes: crate::wb::Remotes::default(),
            wb_endpoint: None,
            mismatch_streak: HashMap::new(),
            day_start_secs,
            trends,
            pending_writes: Vec::new(),
            pending_deletes: Vec::new(),
            boot_unix: util::now_unix(),
            blackout_active: false,
            next_sweep: sim_time,
            last_sweep: sim_time,
            recorder,
            blinks: HashMap::new(),
            capture: None,
            headless: false,
            last_pages: Instant::now() - Duration::from_secs(60),
            rng: Rng::new(seed ^ util::now_unix()),
            next_arrival: sim_time,
            next_crosscheck: sim_time,
            next_sample: sim_time,
            sim_counter: 0,
            req_counter: 0,
            gpio_seq: 0,
            rename_seq: 0,
            dirty: true,
            last_persist: Instant::now() - PERSIST_EVERY,
            advertised: HashMap::new(),
            sim_on_disk,
            production_stats: BTreeMap::new(),
            next_production_arrival: Vec::new(),
            next_building_arrival: sim_time,
            next_olympics_arrival: sim_time,
            bookings,
            next_sim_booking: sim_time,
        };
        let now = rt.clock_abs();
        rt.bookings.rebase(now);
        let mut f = rt.fader.clone();
        rt.resolve_productions(&mut f);
        rt.fader = f;
        rt.sync_productions();
        rt.ensure_folders()?;
        if !rt.layout.fader().is_file() {
            util::write_json(&rt.layout.fader(), &rt.fader)?;
        }
        if !rt.layout.crosspoint_settings().is_file() {
            util::write_json(&rt.layout.crosspoint_settings(), &rt.crosspoints.settings)?;
        }
        if !rt.layout.vendor_policy().is_file() {
            util::write_json(&rt.layout.vendor_policy(), &rt.policy)?;
        }
        let backlog = rt.sim_on_disk.len();
        rt.prune_simulated();
        if backlog > SIM_RECORDS_ON_DISK {
            rt.note(format!("{} old simulator records in TRUNK-USERS; removing {} in the background", backlog, backlog - SIM_RECORDS_ON_DISK));
        }
        rt.note(format!(
            "booted site {}: {} protocols, {} sites, {} frames, {} manuals read",
            rt.site,
            rt.repertoire.protocols.len(),
            rt.sites.sites.len(),
            rt.state.frames.len(),
            rt.repertoire.documents
        ));
        Ok(rt)
    }

    /// Frames by protocol, for wildcard announces from simulators.
    pub(super) fn frames_by_protocol(&self) -> HashMap<String, Vec<String>> {
        let mut m: HashMap<String, Vec<String>> = HashMap::new();
        for f in &self.state.frames {
            m.entry(f.protocol.clone()).or_default().push(f.id.clone());
        }
        m
    }

    /// Record a user preference: anything a person set, in TRUNK-GLOBAL.
    pub fn pref(&mut self, kind: &str, who: Option<&str>, value: serde_json::Value) {
        self.pref_seq += 1;
        let p = Preference { seq: self.pref_seq, at: util::now_iso(), kind: kind.into(), who: who.map(String::from), value };
        if let Ok(j) = serde_json::to_string(&p) {
            let _ = util::append_line_capped(&self.layout.preferences(), &j, util::LOG_CAP);
        }
        self.recent_prefs.push_back(p);
        if self.recent_prefs.len() > 300 {
            self.recent_prefs.pop_front();
        }
    }

    pub fn set_globe(&mut self, g: GlobeConfig) -> io::Result<GlobeConfig> {
        self.globe = g;
        util::write_json(&self.layout.globe_config(), &self.globe)?;
        self.pref("globe", None, serde_json::to_value(&self.globe).unwrap_or_default());
        self.dirty = true;
        Ok(self.globe.clone())
    }

    /// Set the simulated clock to a UTC hour of day (scrubbing the timeline).
    pub fn set_clock_hour(&mut self, hour: f64) {
        let hour = hour.rem_euclid(24.0);
        self.day_start_secs = hour * 3600.0 - self.sim_time;
        self.note(format!("clock scrubbed to {}", self.clock()));
        self.pref("clock", None, serde_json::json!({ "hour": hour, "clock": self.clock() }));
        self.new_run("clock");
        self.dirty = true;
    }

    /// Usage per region: every site with its local time, load multiplier,
    /// live calls and trunks up.
    pub fn regions(&self) -> Vec<serde_json::Value> {
        let utc = self.time_of_day();
        // Indexed once (ROAD-3469): per site it rescanned every frame,
        // connection and trunk, and per frame every connection again.
        let mut by_site: HashMap<&str, Vec<&Frame>> = HashMap::new();
        let mut sites_of: HashMap<&str, Vec<&str>> = HashMap::new();
        for f in &self.state.frames {
            by_site.entry(f.site.as_str()).or_default().push(f);
            let v = sites_of.entry(f.id.as_str()).or_default();
            if !v.contains(&f.site.as_str()) {
                v.push(f.site.as_str());
            }
        }
        // Each thing counts once per site it touches.
        let count = |pairs: &mut dyn Iterator<Item = (&str, &str)>| {
            let mut n: HashMap<&str, usize> = HashMap::new();
            for (a, b) in pairs {
                let mut hit: Vec<&str> = Vec::new();
                for f in [a, b] {
                    for site in sites_of.get(f).into_iter().flatten() {
                        if !hit.contains(site) {
                            hit.push(site);
                        }
                    }
                }
                for site in hit {
                    *n.entry(site).or_default() += 1;
                }
            }
            n
        };
        let calls = count(&mut self.state.connections.iter().map(|c| (c.from_frame.as_str(), c.to_frame.as_str())));
        let trunks = count(&mut self.state.trunks.iter().map(|t| (t.a_frame.as_str(), t.b_frame.as_str())));
        let live = self.state.live_ports_by_frame();
        let mut out = Vec::new();
        for s in &self.sites.sites {
            let Some(frames) = by_site.get(s.name.as_str()) else { continue };
            let local = DaySchedule::local_tod(utc, s.lon);
            let l = local as u64;
            out.push(serde_json::json!({
                "site": s.name, "slug": s.slug, "country": s.country, "tier": s.tier,
                "lat": s.lat, "lon": s.lon, "frames": frames.len(),
                "local_clock": format!("{:02}:{:02}", l / 3600, (l % 3600) / 60),
                "load": self.fader.day.multiplier(local),
                "calls": calls.get(s.name.as_str()).copied().unwrap_or(0),
                "trunks": trunks.get(s.name.as_str()).copied().unwrap_or(0),
                "panels_live": frames.iter().map(|f| live.get(f.id.as_str()).map_or(0, BTreeMap::len)).sum::<usize>(),
            }));
        }
        out
    }

    /// Load multiplier for a frame at its site's local time.
    pub(super) fn frame_multiplier(&self, f: &Frame) -> f64 {
        match f.lon {
            Some(lon) => self.fader.day.multiplier_at(self.time_of_day(), lon),
            None => self.load_multiplier(),
        }
    }

    pub(super) fn ensure_folders(&self) -> io::Result<()> {
        for d in [
            self.layout.advertisement(),
            self.layout.interface(),
            self.layout.usage(),
            self.layout.users(),
            self.layout.cross_points(),
            self.layout.seeks_dir(),
            self.layout.simulator(),
            self.layout.relay(),
            self.layout.global(),
            self.layout.sdk(),
        ] {
            fs::create_dir_all(d)?;
        }
        Ok(())
    }

    // ----------------------------------------------------------------------
    // Deferred file writes
    // ----------------------------------------------------------------------

    pub(super) fn queue_text(&mut self, path: PathBuf, text: String) {
        // A later write to the same path replaces the earlier one.
        self.pending_writes.retain(|(p, _)| p != &path);
        self.pending_writes.push((path, text));
    }

    pub(super) fn queue_json<T: serde::Serialize>(&mut self, path: PathBuf, value: &T) {
        match serde_json::to_string_pretty(value) {
            Ok(text) => self.queue_text(path, text),
            Err(e) => self.note(format!("could not serialize {}: {e}", path.display())),
        }
    }

    /// Take everything queued: writes, and every pending delete (the caller
    /// hands deletes to the janitor thread so a slow mount never holds up
    /// the tick). Call with the lock held, then release it and pass the
    /// result to [`Runtime::flush`].
    pub fn take_writes(&mut self) -> (Vec<(PathBuf, String)>, Vec<PathBuf>) {
        (std::mem::take(&mut self.pending_writes), std::mem::take(&mut self.pending_deletes))
    }

    /// Write queued files. Runs without the lock. Deletes are returned to
    /// the caller for the janitor.
    pub fn flush((writes, deletes): (Vec<(PathBuf, String)>, Vec<PathBuf>)) -> Vec<PathBuf> {
        for (path, text) in writes {
            if let Err(e) = util::write_text(&path, &text) {
                apk_plugin_runner::elog!(error, "write {} failed: {e}", path.display());
            }
        }
        deletes
    }

    pub fn note(&mut self, msg: String) {
        let line = format!("{} {msg}", util::now_iso());
        // Headless (`simulate`) notes every call: kept for the pages, never printed.
        if !self.headless {
            eprintln!("{line}");
        }
        self.log.push_back(line);
        if self.log.len() > 200 {
            self.log.pop_front();
        }
    }
}
