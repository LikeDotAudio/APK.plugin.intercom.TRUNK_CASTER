//! The heartbeat: `tick()` and everything it drives.
//!
//! Part of `impl Runtime`; the struct and its fields live in `runtime.rs`.

use super::*;

impl Runtime {
    // ----------------------------------------------------------------------
    // Heartbeat
    // ----------------------------------------------------------------------

    /// Start the Ward-Beck TCP port.
    pub fn listen_wb(&mut self, addr: &str) -> io::Result<()> {
        self.hub.listen(addr)?;
        self.wb_endpoint = Some(addr.to_string());
        Ok(())
    }

    /// Remote frames: announcements get the frame's full state, check-ins
    /// are compared with what we believe, acks are counted.
    pub(super) fn process_remotes(&mut self) {
        let by_proto = self.frames_by_protocol();
        let events = self.hub.drain(&mut self.remotes, &by_proto);
        for ev in events {
            match ev {
                crate::wb::Event::Announce { client, frame } => {
                    if self.state.frame(&frame).is_none() {
                        self.note(format!("remote announced unknown frame {frame}; ignoring"));
                        continue;
                    }
                    let lines = self.crosspoints.frame_state(&self.state, &frame);
                    let n = self.hub.send_to(client, &lines, &mut self.remotes);
                    let peer = self.remotes.frames.get(&frame).map(|r| r.peer.clone()).unwrap_or_default();
                    self.note(format!("remote {peer} hosts {frame}: sent {n} line(s) of state"));
                    self.dirty = true;
                }
                crate::wb::Event::Checkin { frame, reported_closed } => {
                    let ours = self.crosspoints.current.iter().filter(|c| c.frame == frame).count();
                    let streak = self.mismatch_streak.entry(frame.clone()).or_default();
                    if reported_closed != ours {
                        *streak += 1;
                        if *streak == 2 {
                            self.note(format!("remote {frame} reports {reported_closed} crosspoints, we have {ours}: resending state"));
                            let lines = self.crosspoints.frame_state(&self.state, &frame);
                            for l in &lines {
                                self.hub.send(&frame, l, &mut self.remotes);
                            }
                        }
                    } else {
                        *streak = 0;
                    }
                }
                crate::wb::Event::Ack => {}
            }
        }
    }

    /// Push freshly generated lines to the remotes hosting their frames.
    pub(super) fn push_lines(&mut self, lines: &[crate::sdk::wardbeck::Line]) {
        if self.remotes.frames.is_empty() {
            return;
        }
        for l in lines {
            self.hub.send(&l.frame, l, &mut self.remotes);
            if !l.is_local() {
                self.hub.send(&l.out_frame, l, &mut self.remotes);
            }
        }
    }

    /// One heartbeat. `wall_dt` is wall-clock seconds since the last tick.
    pub fn tick(&mut self, wall_dt: f64) -> io::Result<()> {
        self.reload_fader();
        self.crosspoints.reload_settings();
        if self.fader.speed > 0.0 {
            self.sim_time += wall_dt * self.fader.speed;
        }
        self.process_remotes();
        self.daily_reset()?;

        self.expire_simulated()?;
        self.synthetic_load()?;
        self.run_bookings();

        if self.sim_time >= self.next_crosscheck {
            self.run_crosscheck();
            let every = self.fader.crosscheck_every_seconds.max(0.1);
            self.next_crosscheck = self.sim_time + every;
        }
        if self.sim_time >= self.next_sample {
            self.sample()?;
            let every = self.fader.sample_every_seconds.max(0.1);
            self.next_sample = self.sim_time + every;
        }
        if self.crosspoints.checkin_due() {
            // Make sure the crosspoint view is current before restating it.
            let lines = self.crosspoints.sync(&self.state, Some(self.sim_time))?;
            self.push_lines(&lines);
            let n = self.crosspoints.checkin(&self.state)?;
            self.note(format!("check-in: {n} frames restated, {} crosspoints closed", self.crosspoints.current.len()));
            // A check-in that found nothing moved leaves nothing to persist
            // (ROAD-3469: it rewrote the whole state every two seconds, idle).
            if !lines.is_empty() {
                self.dirty = true;
            }
        }

        if self.dirty && !self.headless && self.last_persist.elapsed() >= PERSIST_EVERY {
            self.persist()?;
        }
        Ok(())
    }

    /// The `status` telemetry frame the pages apply (also what `simulate` records).
    pub fn status_message(&self) -> serde_json::Value {
        let st = self.status();
        let msg = serde_json::json!({
            "type": "status",
            "build": env!("CARGO_PKG_VERSION"),
            "status": st,
            "clock": self.clock(),
            "hour": self.time_of_day() / 3600.0,
            "load": self.load_multiplier(),
            "fader": { "speed": self.fader.speed, "running": self.fader.running, "preset": self.fader.preset },
            "productions": self.production_samples(),
            "blackout": self.blackout_active,
            "muted": self.state.connections.iter().filter(|c| c.muted).count(),
            "log": self.log.iter().rev().take(12).collect::<Vec<_>>(),
            "wardbeck": self.crosspoints.recent_wb.iter().rev().take(8).collect::<Vec<_>>(),
            "continents": self.continent_totals(),
            "lines": self.lines().into_iter().take(60).collect::<Vec<_>>(),
            "run": { "id": self.recorder.current.id, "summary": self.recorder.current.summary },
            "dirty": self.dirty,
        });
        msg
    }

    pub(super) fn reload_fader(&mut self) {
        if let Ok(f) = util::read_json::<Fader>(&self.layout.fader()) {
            if f.day.start_hour >= 0.0 && f.day.start_hour != self.fader.day.start_hour {
                // Re-anchor the day so "now" is the requested hour.
                self.day_start_secs = f.day.start_hour * 3600.0 - self.sim_time;
            }
            let mut f = Self::sane(f);
            self.resolve_productions(&mut f);
            if crate::recorder::Recorder::parameters_changed(&self.fader, &f) {
                self.fader = f;
                self.sync_productions();
                self.new_run("fader-file");
            }
        }
    }

    /// A production with no studio named (or one that does not exist) gets
    /// a capital's first frame, striding through the capitals so several
    /// productions land on different continents. Deterministic, so the
    /// file and the memory agree.
    pub(super) fn resolve_productions(&self, f: &mut Fader) {
        let capitals: Vec<&Site> = self.sites.sites.iter().filter(|s| s.tier == Tier::Capital).collect();
        let n = capitals.len();
        for (i, p) in f.productions.iter_mut().enumerate() {
            if p.studio.is_empty() || self.state.frame(&p.studio).is_none() {
                if n == 0 {
                    continue;
                }
                let site = capitals[(i * 7 + 3) % n];
                if let Some(fr) = self.state.frames.iter().find(|fr| fr.site == site.name) {
                    p.studio = fr.id.clone();
                }
            }
            if let Some(fr) = self.state.frame(&p.studio) {
                p.trunks = p.trunks.clamp(1, fr.casters.max(1));
            }
        }
        // The Olympics venue: a capital on the far side of the list from
        // the productions.
        let o = &mut f.day.olympics;
        if (o.venue.is_empty() || self.state.frame(&o.venue).is_none()) && n > 0 {
            let site = capitals[(n / 2 + 1) % n];
            if let Some(fr) = self.state.frames.iter().find(|fr| fr.site == site.name) {
                o.venue = fr.id.clone();
            }
        }
        if let Some(fr) = self.state.frame(&o.venue) {
            o.trunks = o.trunks.clamp(1, fr.casters.max(1));
        }
    }

    /// The Olympics venue as a production, for the caller counters.
    pub(super) fn olympics_production(&self) -> Production {
        let o = &self.fader.day.olympics;
        Production {
            enabled: o.enabled && self.fader.day.enabled,
            name: OLYMPICS.into(),
            studio: o.venue.clone(),
            trunks: o.trunks,
            calls_per_minute: o.calls_per_minute,
            mean_hold_seconds: o.mean_hold_seconds,
            start_hour: -1.0,
            end_hour: -1.0,
            every_minutes: 0.0,
            at_minute: 0.0,
            for_minutes: 0.0,
        }
    }

    /// The productions changed: every one starts its arrivals now and has
    /// a counter row.
    pub(super) fn sync_productions(&mut self) {
        self.next_production_arrival = vec![self.sim_time; self.fader.productions.len()];
        for p in &self.fader.productions {
            let e = self.production_stats.entry(p.name.clone()).or_default();
            e.studio = p.studio.clone();
            e.trunks = p.trunks;
        }
    }

    /// Every production's counters right now.
    pub fn production_samples(&self) -> BTreeMap<String, ProductionSample> {
        let utc = self.time_of_day();
        let mut out = BTreeMap::new();
        for p in &self.fader.productions {
            let mut s = self.production_stats.get(&p.name).cloned().unwrap_or_default();
            s.studio = p.studio.clone();
            s.trunks = p.trunks;
            s.live = self.state.connections.iter().filter(|c| c.to_frame == p.studio && c.why.as_deref() == Some(p.name.as_str()) && !c.muted).count();
            s.trunks_used = self.state.used_casters(&p.studio);
            let lon = self.state.frame(&p.studio).and_then(|f| f.lon).unwrap_or(0.0);
            s.on_air = !self.blackout_active && p.on_air_at(DaySchedule::local_tod(utc, lon));
            out.insert(p.name.clone(), s);
        }
        let o = self.olympics_production();
        if o.enabled && self.state.frame(&o.studio).is_some() {
            let mut s = self.production_stats.get(OLYMPICS).cloned().unwrap_or_default();
            s.studio = o.studio.clone();
            s.trunks = o.trunks;
            s.live = self.state.connections.iter().filter(|c| c.to_frame == o.studio && c.why.as_deref() == Some(OLYMPICS) && !c.muted).count();
            s.trunks_used = self.state.used_casters(&o.studio);
            s.on_air = !self.blackout_active && self.fader.day.olympics.on_air_at(utc);
            out.insert(OLYMPICS.into(), s);
        }
        out
    }

    /// Apply an event preset: a complete fader, and the clock set just before
    /// its one major event, in local time where the event happens (the first
    /// production's studio, else the anchor zone).
    pub fn apply_preset(&mut self, id: &str) -> Result<Fader, String> {
        let p = presets(&self.fader).into_iter().find(|p| p.id == id).ok_or_else(|| format!("no event preset {id}"))?;
        let mut f = p.fader.clone();
        self.resolve_productions(&mut f);
        let offset = f.productions.first().and_then(|x| self.state.frame(&x.studio)).and_then(|fr| fr.lon).map(|lon| lon / 15.0).unwrap_or_else(|| self.globe.anchor().offset_hours);
        f.day.start_hour = p.start_utc_hour(offset);
        self.day_start_secs = f.day.start_hour * 3600.0 - self.sim_time;
        // Pressing the same event again restarts it, so it needs its own run.
        let same = !crate::recorder::Recorder::parameters_changed(&self.fader, &f);
        self.set_fader(f).map_err(|e| e.to_string())?;
        if same {
            self.new_run("preset");
        }
        let studios: Vec<String> = self.fader.productions.iter().map(|x| format!("{} at {} ({} trunks, {} callers/min)", x.name, x.studio, x.trunks, x.calls_per_minute)).collect();
        self.note(format!("event: {} applied, clock {} UTC{}{}", p.name, self.clock(), if studios.is_empty() { "" } else { ": " }, studios.join("; ")));
        Ok(self.fader.clone())
    }

    /// The fader is always ready to go: never NaN, never negative, never a
    /// zero interval that would spin.
    pub(super) fn sane(mut f: Fader) -> Fader {
        let fix = |v: &mut f64, lo: f64, hi: f64, dflt: f64| {
            if !v.is_finite() {
                *v = dflt;
            }
            *v = v.clamp(lo, hi);
        };
        fix(&mut f.speed, 0.0, 3600.0, 1.0);
        fix(&mut f.requests_per_minute, 0.0, 100_000.0, 30.0);
        fix(&mut f.mean_hold_seconds, 1.0, 86_400.0, 90.0);
        fix(&mut f.crosscheck_every_seconds, 0.1, 86_400.0, 5.0);
        fix(&mut f.sample_every_seconds, 0.1, 86_400.0, 5.0);
        fix(&mut f.bookings_per_hour, 0.0, 10_000.0, 12.0);
        fix(&mut f.in_building_calls_per_hour, 0.0, 100_000.0, 100.0);
        let o = &mut f.day.olympics;
        fix(&mut o.hour, 0.0, 23.99, 19.0);
        fix(&mut o.hours, 0.25, 12.0, 2.0);
        fix(&mut o.peak, 1.0, 100.0, 5.0);
        fix(&mut o.calls_per_minute, 0.0, 100_000.0, 3000.0);
        fix(&mut o.mean_hold_seconds, 1.0, 86_400.0, 120.0);
        if o.trunks == 0 {
            o.trunks = 8;
        }
        fix(&mut f.day.hourly_news, 1.0, 100.0, 3.0);
        fix(&mut f.day.radio_prep, 1.0, 100.0, 2.0);
        fix(&mut f.day.overnight, 0.0, 1.0, 0.3);
        f.day.newscasts.retain(|n| n.hour.is_finite() && n.peak.is_finite());
        for n in &mut f.day.newscasts {
            n.hour = n.hour.rem_euclid(24.0);
            n.peak = n.peak.clamp(1.0, 100.0);
        }
        let mut seen: Vec<String> = Vec::new();
        for p in &mut f.productions {
            fix(&mut p.calls_per_minute, 0.0, 100_000.0, 1000.0);
            fix(&mut p.mean_hold_seconds, 1.0, 86_400.0, 90.0);
            fix(&mut p.start_hour, -1.0, 24.0, -1.0);
            fix(&mut p.end_hour, -1.0, 24.0, -1.0);
            if p.trunks == 0 {
                p.trunks = 8;
            }
            p.name = p.name.trim().to_string();
            if p.name.is_empty() {
                p.name = "Production".into();
            }
            while seen.contains(&p.name) {
                p.name.push_str(" 2");
            }
            seen.push(p.name.clone());
        }
        f
    }

    /// Quick fader: speed and run/pause only, the rest untouched.
    pub fn quick_fader(&mut self, speed: Option<f64>, running: Option<bool>) -> io::Result<Fader> {
        let mut f = self.fader.clone();
        if let Some(s) = speed {
            f.speed = s;
        }
        if let Some(r) = running {
            f.running = r;
        }
        self.set_fader(f)?;
        Ok(self.fader.clone())
    }

    /// Simulated time of day, seconds since midnight.
    pub fn time_of_day(&self) -> f64 {
        (self.day_start_secs + self.sim_time).rem_euclid(86_400.0)
    }

    /// The simulated day number, for the day-by-day trunk trends.
    pub fn sim_day(&self) -> i64 {
        ((self.day_start_secs + self.sim_time) / 86_400.0).floor() as i64
    }

    /// The simulated hour of day, 0..24.
    pub fn sim_hour(&self) -> usize {
        ((self.time_of_day() / 3600.0) as usize).min(23)
    }

    /// Current load multiplier from the news-cycle schedule.
    pub fn load_multiplier(&self) -> f64 {
        self.fader.day.multiplier(self.time_of_day())
    }

    /// "17:58:03" for the simulated clock.
    pub fn clock(&self) -> String {
        let t = self.time_of_day() as u64;
        format!("{:02}:{:02}:{:02}", t / 3600, (t % 3600) / 60, t % 60)
    }

    pub fn set_fader(&mut self, f: Fader) -> io::Result<()> {
        if f.day.start_hour >= 0.0 && f.day.start_hour != self.fader.day.start_hour {
            self.day_start_secs = f.day.start_hour * 3600.0 - self.sim_time;
        }
        let mut f = Self::sane(f);
        self.resolve_productions(&mut f);
        let changed = crate::recorder::Recorder::parameters_changed(&self.fader, &f);
        self.fader = f;
        util::write_json(&self.layout.fader(), &self.fader)?;
        self.pref("fader", None, serde_json::to_value(&self.fader).unwrap_or_default());
        if changed {
            self.sync_productions();
            self.new_run("fader");
        }
        Ok(())
    }

    /// A simulation parameter changed: close the run, start a fresh one, so
    /// every metric belongs to the parameters that produced it.
    pub(super) fn new_run(&mut self, reason: &str) {
        let (id, s) = self.recorder.restart(&self.fader, &self.state.counters, self.sim_time, self.state.frames.len(), self.sites.sites.len(), reason);
        self.note(format!(
            "run {id} closed ({}): {} samples, {} granted, {} denied, peak {} live, avg channel util {:.0}%; new run started",
            reason,
            s.samples,
            s.granted,
            s.denied,
            s.peak_live,
            s.avg_channel_utilization * 100.0
        ));
        self.dirty = true;
    }
}
