//! The simulator: the fader, the synthetic load and the simulated clock.
//!
//! Part of `impl Runtime`; the struct and its fields live in `runtime.rs`.

use super::*;

impl Runtime {
    // ----------------------------------------------------------------------
    // Simulator
    // ----------------------------------------------------------------------

    /// Calls whose hold ran out are parked (connected, muted); lines whose
    /// green lease ran out go red and are parked too (bandwidth on hold).
    /// The round-robin sweep releases what was parked before the last sweep.
    pub(super) fn expire_simulated(&mut self) -> io::Result<()> {
        let parked = self.state.expire(self.sim_time);
        let red = self.state.hold_red(self.sim_time, self.fader.lease_seconds);
        if !parked.is_empty() || !red.is_empty() {
            self.dirty = true;
        }
        for id in &red {
            if let Some(c) = self.state.connection(id)
                && c.origin != "simulator" {
                    self.note(format!("line {id} ({}) went red: lease of {}s ran out, bandwidth on hold", c.who, self.fader.lease_seconds as u64));
                }
        }
        if self.sim_time >= self.next_sweep {
            let since = self.last_sweep;
            let released = self.state.sweep(since);
            for c in &released {
                self.finish_release(c)?;
            }
            if !released.is_empty() {
                self.note(format!("round-robin sweep: released {} parked line(s)", released.len()));
            }
            self.last_sweep = self.sim_time;
            self.next_sweep = self.sim_time + self.fader.round_robin_seconds.max(1.0);
        }
        Ok(())
    }

    /// The daily reset: at the blackout's start everything disconnects and
    /// every sender is reset (remotes get OPEN for everything, then an
    /// empty check-in); at its end traffic reconnects and a new run starts.
    pub(super) fn daily_reset(&mut self) -> io::Result<()> {
        let now_in = self.fader.day.blackout.active_at(self.time_of_day());
        if now_in && !self.blackout_active {
            self.blackout_active = true;
            let released = self.state.release_all();
            for c in &released {
                self.finish_release(c)?;
            }
            // Push the OPEN lines now, then restate every remote frame as empty.
            let lines = self.crosspoints.sync(&self.state, Some(self.sim_time))?;
            self.push_lines(&lines);
            let frames: Vec<String> = self.remotes.frames.keys().cloned().collect();
            for f in frames {
                let state_lines = self.crosspoints.frame_state(&self.state, &f);
                for l in &state_lines {
                    self.hub.send(&f, l, &mut self.remotes);
                }
            }
            self.note(format!(
                "{} UTC daily reset: disconnected {} line(s), reset {} sender(s); reconnecting at {:02}:00",
                self.clock(),
                released.len(),
                self.remotes.frames.len(),
                self.fader.day.blackout.end_hour as u32
            ));
            self.pref("daily-reset", None, serde_json::json!({ "released": released.len(), "clock": self.clock() }));
            self.dirty = true;
        } else if !now_in && self.blackout_active {
            self.blackout_active = false;
            self.next_arrival = self.sim_time;
            let (id, s) = self.recorder.restart(&self.fader, &self.state.counters, self.sim_time, self.state.frames.len(), self.sites.sites.len(), "blackout-end");
            self.note(format!("{} UTC reconnect: traffic resumes; run {id} closed ({} granted, {} denied)", self.clock(), s.granted, s.denied));
            self.dirty = true;
        }
        Ok(())
    }

    pub(super) fn synthetic_load(&mut self) -> io::Result<()> {
        if self.blackout_active || !self.fader.running || self.fader.speed <= 0.0 {
            self.next_arrival = self.sim_time;
            for t in &mut self.next_production_arrival {
                *t = self.sim_time;
            }
            self.next_building_arrival = self.sim_time;
            self.next_olympics_arrival = self.sim_time;
            return Ok(());
        }
        if self.state.frames.len() < 2 {
            return Ok(());
        }
        // Usage per region: every frame's own local time sets its weight, and
        // the fleet-wide rate is the baseline times the mean weight.
        let weights: Vec<f64> = self.state.frames.iter().map(|f| self.frame_multiplier(f)).collect();
        let mean_mult = weights.iter().sum::<f64>() / weights.len().max(1) as f64;
        let mut spawned = 0;
        if self.fader.requests_per_minute > 0.0 {
            while self.next_arrival <= self.sim_time && spawned < 200 {
                self.spawn_synthetic(&weights);
                spawned += 1;
                let rpm = self.fader.requests_per_minute * mean_mult;
                let mean_gap = 60.0 / rpm.max(0.01);
                self.next_arrival += self.rng.exponential(mean_gap);
            }
        } else {
            self.next_arrival = self.sim_time;
        }
        // Productions: callers from everywhere into one studio while it is
        // on air (studio local time). Busy signals are cheap: they never
        // reach the router.
        if self.next_production_arrival.len() != self.fader.productions.len() {
            self.next_production_arrival = vec![self.sim_time; self.fader.productions.len()];
        }
        let utc = self.time_of_day();
        for i in 0..self.fader.productions.len() {
            let p = self.fader.productions[i].clone();
            let Some(lon) = self.state.frame(&p.studio).map(|f| f.lon.unwrap_or(0.0)) else { continue };
            if !p.on_air_at(DaySchedule::local_tod(utc, lon)) || p.calls_per_minute <= 0.0 {
                self.next_production_arrival[i] = self.sim_time;
                continue;
            }
            let mean_gap = 60.0 / p.calls_per_minute;
            let mut n = 0;
            while self.next_production_arrival[i] <= self.sim_time && n < 2000 {
                self.spawn_production(&p, &weights);
                n += 1;
                let gap = self.rng.exponential(mean_gap);
                self.next_production_arrival[i] += gap;
            }
            // Fell more than a minute behind (the machine cannot keep up):
            // the callers who could not even get a dial tone count as busy.
            let behind = self.sim_time - self.next_production_arrival[i];
            if behind > 60.0 {
                let missed = (behind / mean_gap) as u64;
                let e = self.production_stats.entry(p.name.clone()).or_default();
                e.offered += missed;
                e.busy += missed;
                self.state.counters.denied += missed;
                self.next_production_arrival[i] = self.sim_time;
            }
            spawned += n;
        }
        // The Olympics: one moment for the whole globe, callers from
        // everywhere into the venue while it is on air.
        let o = self.olympics_production();
        if o.enabled && o.calls_per_minute > 0.0 && self.fader.day.olympics.on_air_at(utc) && self.state.frame(&o.studio).is_some() {
            let mean_gap = 60.0 / o.calls_per_minute;
            let mut n = 0;
            while self.next_olympics_arrival <= self.sim_time && n < 2000 {
                self.spawn_production(&o, &weights);
                n += 1;
                self.next_olympics_arrival += self.rng.exponential(mean_gap);
            }
            let behind = self.sim_time - self.next_olympics_arrival;
            if behind > 60.0 {
                let missed = (behind / mean_gap) as u64;
                let e = self.production_stats.entry(OLYMPICS.into()).or_default();
                e.offered += missed;
                e.busy += missed;
                self.state.counters.denied += missed;
                self.next_olympics_arrival = self.sim_time;
            }
            spawned += n;
        } else {
            self.next_olympics_arrival = self.sim_time;
        }
        // Calls inside the building: every site with two or more frames
        // calls between its own frames, a flat rate per site.
        if self.fader.in_building_calls_per_hour > 0.0 && self.next_building_arrival <= self.sim_time {
            let mut by_site: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
            for (i, f) in self.state.frames.iter().enumerate() {
                by_site.entry(f.site.as_str()).or_default().push(i);
            }
            let buildings: Vec<Vec<usize>> = by_site.into_values().filter(|v| v.len() >= 2).collect();
            if buildings.is_empty() {
                self.next_building_arrival = self.sim_time;
            } else {
                let mean_gap = 3600.0 / (self.fader.in_building_calls_per_hour * buildings.len() as f64);
                let mut n = 0;
                while self.next_building_arrival <= self.sim_time && n < 200 {
                    let b = &buildings[self.rng.below(buildings.len())];
                    let a = self.rng.below(b.len());
                    let mut c = self.rng.below(b.len() - 1);
                    if c >= a {
                        c += 1;
                    }
                    let (a, c) = (b[a], b[c]);
                    self.spawn_in_building(a, c);
                    n += 1;
                    self.next_building_arrival += self.rng.exponential(mean_gap);
                }
                if self.sim_time - self.next_building_arrival > 60.0 {
                    self.next_building_arrival = self.sim_time;
                }
                spawned += n;
            }
        }
        if spawned > 0 {
            self.dirty = true;
        }
        Ok(())
    }

    /// One intercom call inside a building: frame to frame at one site.
    pub(super) fn spawn_in_building(&mut self, a: usize, b: usize) {
        self.sim_counter += 1;
        let from = self.state.frames[a].id.clone();
        let to = self.state.frames[b].id.clone();
        let hold = self.rng.exponential(self.fader.mean_hold_seconds.max(1.0));
        let who = SIM_NAMES[self.rng.below(SIM_NAMES.len())];
        let req = Request {
            id: Some(format!("bldg-{}-{:06}", self.boot_unix, self.sim_counter)),
            who: format!("{who} (in building)"),
            from,
            to,
            from_port: None,
            to_port: None,
            why: Some("in building".into()),
            where_: Some(format!("{} sim clock · {}", self.clock(), self.state.frames[a].site)),
            hold_seconds: Some(hold),
            gpio: Vec::new(),
        };
        let _ = self.handle_request(req, "simulator");
    }

    /// One caller into a production's studio. Busy when every trunk made
    /// available (or every user port) at the studio is taken.
    pub(super) fn spawn_production(&mut self, p: &Production, weights: &[f64]) {
        let n = self.state.frames.len();
        let Some(si) = self.state.frames.iter().position(|f| f.id == p.studio) else { return };
        // The caller comes from wherever it is busy right now.
        let total: f64 = weights.iter().sum();
        let mut pick = self.rng.f64() * total;
        let mut a = 0;
        for (i, w) in weights.iter().enumerate() {
            if pick < *w {
                a = i;
                break;
            }
            pick -= w;
            a = i;
        }
        if a == si {
            a = (a + 1) % n;
        }
        let busy = self.state.used_casters(&p.studio) >= p.trunks || self.state.used_user_ports(&p.studio).len() >= self.state.user_ports_of(&p.studio);
        {
            let e = self.production_stats.entry(p.name.clone()).or_default();
            e.offered += 1;
            e.studio = p.studio.clone();
            e.trunks = p.trunks;
            e.on_air = true;
            if busy {
                e.busy += 1;
            }
        }
        if busy {
            self.state.counters.denied += 1;
            return;
        }
        self.sim_counter += 1;
        let from = self.state.frames[a].id.clone();
        let hold = self.rng.exponential(p.mean_hold_seconds.max(1.0));
        let who = SIM_NAMES[self.rng.below(SIM_NAMES.len())];
        let req = Request {
            id: Some(format!("prod-{}-{:06}", self.boot_unix, self.sim_counter)),
            who: format!("{who} (caller)"),
            from,
            to: p.studio.clone(),
            from_port: None,
            to_port: None,
            why: Some(p.name.clone()),
            where_: Some(format!("{} sim clock · {}", self.clock(), p.name)),
            hold_seconds: Some(hold),
            gpio: Vec::new(),
        };
        let reply = self.handle_request(req, "simulator");
        let e = self.production_stats.entry(p.name.clone()).or_default();
        if matches!(reply.status, ReplyStatus::Granted) {
            e.answered += 1;
        } else {
            e.busy += 1;
        }
    }

    pub(super) fn spawn_synthetic(&mut self, weights: &[f64]) {
        self.sim_counter += 1;
        let n = self.state.frames.len();
        // The caller comes from wherever it is busy right now.
        let total: f64 = weights.iter().sum();
        let mut pick = self.rng.f64() * total;
        let mut a = 0;
        for (i, w) in weights.iter().enumerate() {
            if pick < *w {
                a = i;
                break;
            }
            pick -= w;
            a = i;
        }
        let mut b = self.rng.below(n - 1);
        if b >= a {
            b += 1;
        }
        let from = self.state.frames[a].id.clone();
        let to = self.state.frames[b].id.clone();
        let hold = self.rng.exponential(self.fader.mean_hold_seconds.max(1.0));
        let who = SIM_NAMES[self.rng.below(SIM_NAMES.len())];
        let why = SIM_REASONS[self.rng.below(SIM_REASONS.len())];
        let gpio = if self.rng.below(4) == 0 {
            vec![GpioCommand { connection: None, pin: 1 + self.rng.below(8) as u32, state: true, function: None, note: Some("call light".into()) }]
        } else {
            Vec::new()
        };
        let req = Request {
            id: Some(format!("sim-{}-{:06}", self.boot_unix, self.sim_counter)),
            who: format!("{who} (sim)"),
            from,
            to,
            from_port: None,
            to_port: None,
            why: Some(why.into()),
            where_: Some(format!("{} sim clock", self.clock())),
            hold_seconds: Some(hold),
            gpio,
        };
        let _ = self.handle_request(req, "simulator");
    }
}
