//! TRUNK-CASTER-INTERFACE: route, release and the other requests.
//!
//! Part of `impl Runtime`; the struct and its fields live in `runtime.rs`.

use super::*;

impl Runtime {
    // ----------------------------------------------------------------------
    // TRUNK-CASTER-INTERFACE
    // ----------------------------------------------------------------------

    /// Route a request from any origin, rename the ports after the caller,
    /// send any GPIO that came with it, and record it in TRUNK-USERS.
    pub fn handle_request(&mut self, mut req: Request, origin: &str) -> Reply {
        let id = match req.id.clone() {
            Some(id) if !id.trim().is_empty() => id,
            _ => {
                self.req_counter += 1;
                format!("req-{}-{:04}", util::now_unix(), self.req_counter)
            }
        };
        req.id = Some(id.clone());
        let expires = req.hold_seconds.map(|h| self.sim_time + h.max(0.0));

        // The daily reset: nothing connects between 11:00 and 12:00.
        if self.blackout_active {
            let reason = format!(
                "daily reset: everything is disconnected until {:02}:00 UTC on the simulated clock",
                self.fader.day.blackout.end_hour as u32
            );
            self.state.counters.denied += 1;
            let rec = users::from_request(&id, &req, origin, &Err(reason.clone()));
            self.queue_json(users::record_path(&self.layout.users(), &id), &rec);
            self.push_record(rec);
            self.dirty = true;
            return reply(&id, ReplyStatus::Denied, None, Some(reason), util::now_iso());
        }

        // Park and sweep: a parked line between these frames is picked up
        // again, unmuted, with no new trunking.
        if let Some(parked) = self.state.find_parked(&req.from, &req.to)
            && let Some(c) = self.state.unmute(&parked, &req.who, self.sim_time, req.hold_seconds) {
                self.note(format!("picked up parked line {} for {} ({} -> {}), reconnect #{}", c.id, c.who, c.from_frame, c.to_frame, c.reconnects));
                for mut g in req.gpio.clone() {
                    g.connection = Some(c.id.clone());
                    let _ = self.gpio(g);
                }
                let rec = users::from_request(&id, &req, origin, &Ok(c.clone()));
                self.queue_json(users::record_path(&self.layout.users(), &id), &rec);
                self.push_record(rec);
                let (day, hour) = (self.sim_day(), self.sim_hour());
                self.trends.used(&c, day, hour, &util::now_iso(), self.sim_time);
                self.dirty = true;
                let c = self.state.connection(&parked).cloned().unwrap_or(c);
                return reply(&id, ReplyStatus::Granted, Some(c), Some("picked up a parked line".into()), util::now_iso());
            }

        let mut outcome = self.state.route(RouteAsk {
            id: &id,
            who: &req.who,
            from: &req.from,
            to: &req.to,
            from_port: req.from_port,
            to_port: req.to_port,
            why: req.why.as_deref(),
            where_: req.where_.as_deref(),
            origin,
            sim_now: self.sim_time,
            expires_at_sim: expires,
        });

        // No capacity: a red line (lease run out, bandwidth on hold) touching
        // either frame is first priority to be reclaimed. Then try once more.
        if matches!(&outcome, Err(e) if e.contains("no capacity")) {
            let lease = self.fader.lease_seconds;
            if let Some(dead) = self.state.reclaim_for(&req.from, &req.to, self.sim_time, lease) {
                self.note(format!("reclaimed red line {} ({}, unused {}s) for {}", dead.id, dead.who, (self.sim_time - dead.last_used_sim) as u64, req.who));
                let _ = self.finish_release(&dead);
                self.state.counters.denied = self.state.counters.denied.saturating_sub(1);
                outcome = self.state.route(RouteAsk {
                    id: &id,
                    who: &req.who,
                    from: &req.from,
                    to: &req.to,
                    from_port: req.from_port,
                    to_port: req.to_port,
                    why: req.why.as_deref(),
                    where_: req.where_.as_deref(),
                    origin,
                    sim_now: self.sim_time,
                    expires_at_sim: expires,
                });
            }
        }

        let outcome = match outcome {
            Ok(c) => {
                let (from, fp, to, tp, who) = (c.from_frame.clone(), c.from_port, c.to_frame.clone(), c.to_port, c.who.clone());
                let (day, hour) = (self.sim_day(), self.sim_hour());
                self.trends.used(&c, day, hour, &util::now_iso(), self.sim_time);
                self.set_port_label(&from, fp, Label::new(&who), Some(&id), origin);
                self.set_port_label(&to, tp, Label::new(&who), Some(&id), origin);
                for mut g in req.gpio.clone() {
                    g.connection = Some(id.clone());
                    if let Err(e) = self.gpio(g) {
                        self.note(format!("gpio on {id} failed: {e}"));
                    }
                }
                // Re-read so the reply carries the GPIO count.
                Ok(self.state.connection(&id).cloned().unwrap_or(c))
            }
            Err(e) => Err(e),
        };

        let rec = users::from_request(&id, &req, origin, &outcome);
        self.queue_json(users::record_path(&self.layout.users(), &id), &rec);
        if origin == "simulator" {
            self.sim_on_disk.push_back(id.clone());
            self.prune_simulated();
        }
        self.push_record(rec);
        match &outcome {
            Ok(c) => self.note(format!(
                "granted {id}: {} -> {} for {} ({:?}, {} hop(s))",
                c.from_frame,
                c.to_frame,
                c.who,
                c.kind,
                c.hops.len()
            )),
            Err(e) => self.note(format!("denied {id}: {e}")),
        }
        self.dirty = true;
        reply(
            &id,
            if outcome.is_ok() { ReplyStatus::Granted } else { ReplyStatus::Denied },
            outcome.as_ref().ok().cloned(),
            outcome.err(),
            util::now_iso(),
        )
    }

    /// Release from the HTTP API or the pages.
    pub fn release(&mut self, id: &str) -> Reply {
        let released = self.state.release(id);
        if let Some(c) = &released {
            let _ = self.finish_release(c);
            self.note(format!("released {id} after {}s", c.connected_for(util::now_unix())));
        }
        reply(
            id,
            if released.is_some() { ReplyStatus::Released } else { ReplyStatus::Denied },
            released,
            None,
            util::now_iso(),
        )
    }

    pub(super) fn finish_release(&mut self, c: &Connection) -> io::Result<()> {
        let sim_now = self.sim_time;
        let day = self.sim_day();
        self.trends.released(c, day, &util::now_iso(), sim_now);
        let path = users::record_path(&self.layout.users(), &c.id);
        let updated = match self.recent_records.iter_mut().find(|r| r.id == c.id) {
            Some(r) => {
                users::apply_release(r, c, sim_now);
                Some(r.clone())
            }
            None => None,
        };
        match updated {
            // The record is in memory: queue the rewrite, no disk read needed.
            Some(rec) => self.queue_json(path, &rec),
            // Older record: read and rewrite it inline.
            None => users::mark_released(&self.layout.users(), c, sim_now)?,
        }
        self.dirty = true;
        Ok(())
    }

    pub(super) fn push_record(&mut self, rec: UserRecord) {
        self.recent_records.push_front(rec);
        self.recent_records.truncate(RECENT_RECORDS);
    }

    pub(super) fn prune_simulated(&mut self) {
        let dir = self.layout.users();
        while self.sim_on_disk.len() > SIM_RECORDS_ON_DISK {
            if let Some(id) = self.sim_on_disk.pop_front() {
                let p = users::record_path(&dir, &id);
                // Never delete a record that is still queued to be written.
                self.pending_writes.retain(|(q, _)| q != &p);
                self.pending_deletes.push(p);
            }
        }
    }
}
