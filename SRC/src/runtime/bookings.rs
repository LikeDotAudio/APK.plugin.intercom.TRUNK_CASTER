//! Bookings: ports held for programs on the simulated clock.
//!
//! Part of `impl Runtime`; the struct and its fields live in `runtime.rs`.

use super::*;

impl Runtime {
    // ----------------------------------------------------------------------
    // Bookings: ports held for programs on the simulated clock
    // ----------------------------------------------------------------------

    /// The simulated clock as one number: seconds since midnight UTC of
    /// simulated day 0. Bookings are kept on this clock so a 09:30 booking
    /// stays at 09:30 across restarts and clock moves.
    pub fn clock_abs(&self) -> f64 {
        self.day_start_secs + self.sim_time
    }

    /// UTC time of day (seconds) at absolute clock `t`.
    pub fn tod_at(&self, t: f64) -> f64 {
        t.rem_euclid(86_400.0)
    }

    /// A frame's offset from UTC, seconds (by its longitude, as the day
    /// schedule reckons it).
    pub fn frame_offset_secs(&self, frame: &str) -> f64 {
        self.state.frame(frame).and_then(|f| f.lon).map(|lon| lon / 15.0 * 3600.0).unwrap_or(0.0)
    }

    /// The next simulated time a frame's local clock reads `hour`.
    pub(super) fn next_local(&self, frame: &str, hour: f64) -> f64 {
        let utc = hour * 3600.0 - self.frame_offset_secs(frame);
        self.clock_abs() + (utc - self.time_of_day()).rem_euclid(86_400.0)
    }

    /// Book a port from the editor or the API.
    pub fn book(&mut self, ask: crate::bookings::BookingAsk) -> Result<crate::bookings::Booking, String> {
        use crate::bookings::*;
        let f = self.state.frame(&ask.frame).ok_or_else(|| format!("no frame {}", ask.frame))?;
        if ask.port >= f.user_ports {
            return Err(format!("{} has ports U00..U{:02}", f.id, f.user_ports.saturating_sub(1)));
        }
        if let Some(to) = ask.to.as_deref().filter(|t| !t.is_empty())
            && (to == ask.frame || self.state.frame(to).is_none()) {
                return Err(format!("cannot book a call to {to}"));
            }
        if !ask.start_hour.is_finite() || !(0.0..24.0).contains(&ask.start_hour) {
            return Err("start must be 00:00 to 23:59".into());
        }
        let minutes = if ask.minutes.is_finite() { ask.minutes.clamp(1.0, 24.0 * 60.0) } else { 60.0 };
        let program = ask.program.trim();
        if program.is_empty() {
            return Err("name the program".into());
        }
        let start = self.next_local(&ask.frame, ask.start_hour);
        let end = start + minutes * 60.0;
        if let Some(b) = self.bookings.clash(&ask.frame, ask.port, start, end) {
            return Err(format!("{}:{} is already booked for {} ({})", ask.frame, user_port(ask.port), b.program, b.id));
        }
        let b = Booking {
            id: self.bookings.new_id("editor"),
            frame: ask.frame.clone(),
            port: ask.port,
            kind: ask.kind,
            program: program.to_string(),
            who: ask.who.clone().filter(|w| !w.trim().is_empty()).unwrap_or_else(|| "operator".into()),
            to: ask.to.clone().filter(|t| !t.is_empty()),
            start,
            end,
            daily: ask.daily,
            source: "editor".into(),
            status: BookingStatus::Booked,
            connection: None,
            reason: None,
            created_at: util::now_iso(),
        };
        self.note(format!("booked {} {}:{} for {} ({} min{})", b.id, b.frame, user_port(b.port), b.program, minutes as u64, if b.daily { ", daily" } else { "" }));
        self.pref("booking", Some(&b.who.clone()), serde_json::json!({ "id": b.id, "frame": b.frame, "port": b.port, "program": b.program, "to": b.to, "minutes": minutes, "daily": b.daily }));
        self.bookings.add(b.clone());
        self.dirty = true;
        Ok(b)
    }

    /// Cancel a booking; one on air is released.
    pub fn cancel_booking(&mut self, id: &str) -> Result<(), String> {
        let b = self.bookings.list.iter().find(|b| b.id == id).cloned().ok_or_else(|| format!("no booking {id}"))?;
        if let Some(c) = &b.connection
            && b.status == crate::bookings::BookingStatus::OnAir {
                self.release(c);
            }
        self.bookings.list.retain(|x| x.id != id);
        self.bookings.dirty = true;
        self.dirty = true;
        self.note(format!("booking {id} cancelled ({})", b.program));
        Ok(())
    }

    /// Start what is due, finish what has ended, re-arm daily bookings, and
    /// let the simulated traffic book ahead.
    pub(super) fn run_bookings(&mut self) {
        use crate::bookings::BookingStatus as S;
        let now = self.clock_abs();
        for i in 0..self.bookings.list.len() {
            let (status, start, end, conn) = {
                let b = &self.bookings.list[i];
                (b.status, b.start, b.end, b.connection.clone())
            };
            match status {
                S::Booked if now >= end => self.finish_booking(i, S::Missed, Some("the window passed before it could start".into())),
                S::Booked if now >= start && !self.blackout_active => self.start_booking(i),
                S::OnAir if now >= end => {
                    if let Some(c) = &conn
                        && self.state.connection(c).is_some() {
                            self.release(c);
                        }
                    self.finish_booking(i, S::Done, None);
                }
                // The call went away early (daily reset, released by hand).
                S::OnAir if conn.as_deref().is_some_and(|c| self.state.connection(c).is_none()) => {
                    self.finish_booking(i, S::Done, Some("the call ended before the booking did".into()))
                }
                _ => {}
            }
        }
        let sim_now = self.sim_time;
        if self.fader.running && !self.blackout_active && self.fader.speed > 0.0 && self.fader.bookings_per_hour > 0.0 {
            let mut n = 0;
            while self.next_sim_booking <= sim_now && n < 50 {
                self.sim_booking();
                n += 1;
                self.next_sim_booking += self.rng.exponential(3600.0 / self.fader.bookings_per_hour);
            }
            if n == 50 {
                self.next_sim_booking = sim_now;
            }
        } else {
            self.next_sim_booking = sim_now;
        }
        self.bookings.prune(now);
        if self.bookings.dirty {
            self.dirty = true;
        }
    }

    pub(super) fn start_booking(&mut self, i: usize) {
        use crate::bookings::BookingStatus as S;
        let b = self.bookings.list[i].clone();
        let busy = self.state.used_user_ports(&b.frame).contains(&b.port);
        let Some(to) = b.to.clone() else {
            if busy {
                self.finish_booking(i, S::Failed, Some(format!("{} was in use", user_port(b.port))));
            } else {
                self.bookings.list[i].status = S::OnAir;
                self.bookings.dirty = true;
            }
            return;
        };
        let req = Request {
            id: Some(format!("book-{}-{}", self.boot_unix, b.id)),
            who: b.who.clone(),
            from: b.frame.clone(),
            to,
            from_port: Some(b.port),
            to_port: None,
            why: Some(b.program.clone()),
            where_: Some(format!("booking {} · {}", b.id, b.program)),
            hold_seconds: Some((b.end - self.clock_abs()).max(1.0)),
            gpio: Vec::new(),
        };
        let origin = if b.source == "simulator" { "simulator" } else { "booking" };
        let reply = self.handle_request(req, origin);
        match (reply.status, reply.connection) {
            (ReplyStatus::Granted, Some(c)) => {
                // Latched for the window: never parked, never red, never
                // swept; the booking releases it at its end.
                if let Some(line) = self.state.connections.iter_mut().find(|x| x.id == c.id) {
                    line.latched = true;
                }
                let bk = &mut self.bookings.list[i];
                bk.status = S::OnAir;
                bk.connection = Some(c.id);
                self.bookings.dirty = true;
                if b.source != "simulator" {
                    self.note(format!("booking {} on air: {} on {}:{}", b.id, b.program, b.frame, user_port(b.port)));
                }
            }
            _ => self.finish_booking(i, S::Failed, Some(reply.reason.unwrap_or_else(|| "refused".into()))),
        }
    }

    /// Close a booking; a daily one goes back on the timeline for tomorrow.
    pub(super) fn finish_booking(&mut self, i: usize, status: crate::bookings::BookingStatus, reason: Option<String>) {
        let now = self.clock_abs();
        let b = &mut self.bookings.list[i];
        if b.daily {
            let day = 86_400.0;
            let ahead = ((now - b.start) / day).floor().max(0.0) + 1.0;
            b.start += ahead * day;
            b.end += ahead * day;
            b.status = crate::bookings::BookingStatus::Booked;
            b.connection = None;
            b.reason = reason.map(|r| format!("last time: {r}"));
        } else {
            b.status = status;
            b.reason = reason;
        }
        self.bookings.dirty = true;
    }

    /// The booking desk of the simulated traffic: a port somewhere busy,
    /// held for a production or a routine program a little ahead of time.
    pub(super) fn sim_booking(&mut self) {
        use crate::bookings::*;
        if self.bookings.sim_upcoming() >= SIM_UPCOMING_CAP || self.state.frames.len() < 2 {
            return;
        }
        let weights: Vec<f64> = self.state.frames.iter().map(|f| self.frame_multiplier(f)).collect();
        let total: f64 = weights.iter().sum();
        let mut pick = self.rng.f64() * total;
        let mut a = 0;
        for (i, w) in weights.iter().enumerate() {
            a = i;
            if pick < *w {
                break;
            }
            pick -= w;
        }
        let frame = self.state.frames[a].id.clone();
        let ports = self.state.frames[a].user_ports;
        if ports == 0 {
            return;
        }
        let lead = 10.0 * 60.0 + self.rng.f64() * 4.0 * 3600.0;
        let minutes = self.rng.exponential(40.0).clamp(15.0, 180.0).round();
        let start = self.clock_abs() + lead;
        let end = start + minutes * 60.0;
        let mut port = self.rng.below(ports);
        let mut tries = 0;
        while self.bookings.clash(&frame, port, start, end).is_some() && tries < 8 {
            port = self.rng.below(ports);
            tries += 1;
        }
        if self.bookings.clash(&frame, port, start, end).is_some() {
            return;
        }
        // A production's studio, or a routine program to another frame.
        let prods: Vec<(String, String)> = self
            .fader
            .productions
            .iter()
            .filter(|p| p.enabled && p.studio != frame && self.state.frame(&p.studio).is_some())
            .map(|p| (p.name.clone(), p.studio.clone()))
            .collect();
        let (program, to) = if !prods.is_empty() && self.rng.below(2) == 0 {
            prods[self.rng.below(prods.len())].clone()
        } else {
            let mut b = self.rng.below(self.state.frames.len() - 1);
            if b >= a {
                b += 1;
            }
            (SIM_REASONS[self.rng.below(SIM_REASONS.len())].to_string(), self.state.frames[b].id.clone())
        };
        let kind = if self.rng.below(4) == 0 { PortKind::Input } else { PortKind::Panel };
        let who = SIM_NAMES[self.rng.below(SIM_NAMES.len())];
        let b = Booking {
            id: self.bookings.new_id("simulator"),
            frame,
            port,
            kind,
            program,
            who: format!("{who} (booking desk)"),
            to: Some(to),
            start,
            end,
            daily: false,
            source: "simulator".into(),
            status: BookingStatus::Booked,
            connection: None,
            reason: None,
            created_at: util::now_iso(),
        };
        self.bookings.add(b);
    }

    pub(super) fn run_crosscheck(&mut self) {
        let cc = self.state.crosscheck();
        self.crosschecks_ok += cc.ok as u64;
        self.crosschecks_failed += cc.failures.len() as u64;
        if !cc.failures.is_empty() {
            let shown: Vec<&String> = cc.failures.iter().take(3).collect();
            self.note(format!("CROSS-CHECK FAILED ({}): {:?}", cc.failures.len(), shown));
        }
        self.last_crosscheck = cc;
    }

    pub(super) fn sample(&mut self) -> io::Result<()> {
        // Calls held an hour or more lock their trunks for today, this hour.
        let (day, hour) = (self.sim_day(), self.sim_hour());
        self.trends.observe(&self.state.connections, self.sim_time, day, hour, &util::now_iso());
        let s = Sample {
            sim_time: self.sim_time,
            wall_time: util::now_iso(),
            active: self.state.connections.len(),
            active_via: self.state.connections.iter().filter(|c| c.kind == RouteKind::Via).count(),
            trunks: self.state.trunks.len(),
            granted_total: self.state.counters.granted,
            granted_via_total: self.state.counters.granted_via,
            denied_total: self.state.counters.denied,
            released_total: self.state.counters.released,
            channel_utilization: self.state.channel_utilization(),
            caster_utilization: self.state.caster_utilization(),
            crosschecks_ok: self.crosschecks_ok,
            crosschecks_failed: self.crosschecks_failed,
            time_of_day: self.time_of_day(),
            load_multiplier: self.load_multiplier(),
            muted: self.state.connections.iter().filter(|c| c.muted).count(),
            blackout: self.blackout_active,
            continents: self.calls_per_continent(),
            productions: self.production_samples(),
        };
        self.recorder.sample(&s, &self.state.counters);
        if let Some(c) = &mut self.capture {
            crate::analyzer::record(c, &s);
            // Keep the file on disk fresh every fifteen samples, so a crash
            // never loses more than a minute or so of a long capture.
            if c.samples.len() % 15 == 0 {
                let (p, t) = (crate::analyzer::path_for(&self.layout, &c.id), serde_json::to_string(&c).unwrap_or_default());
                self.queue_text(p, t);
            }
        }
        let (rp, rt) = self.recorder.current_file();
        self.queue_text(rp, rt);
        self.timeline.wire_version = WIRE_VERSION;
        self.timeline.samples.push(s);
        if self.timeline.samples.len() > MAX_SAMPLES {
            let n = self.timeline.samples.len() - MAX_SAMPLES;
            self.timeline.samples.drain(..n);
        }
        let path = self.layout.timeline();
        let text = serde_json::to_string_pretty(&self.timeline).map_err(io::Error::other)?;
        self.queue_text(path, text);
        self.dirty = true;
        Ok(())
    }
}
