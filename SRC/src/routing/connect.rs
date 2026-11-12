//! Routing a connection, committing its plan to trunks, and everything
//! that happens to a line after: release, expiry, parking, red lines,
//! the sweep, reclaim, the daily reset and the cross-check.

use super::*;

impl State {
    // ----------------------------------------------------------------------
    // Routing
    // ----------------------------------------------------------------------

    pub fn route(&mut self, ask: RouteAsk<'_>) -> Result<Connection, String> {
        let RouteAsk { id, who, from, to, from_port, to_port, why, where_, origin, sim_now, expires_at_sim } = ask;
        let check = || -> Result<(), String> {
            if from == to {
                return Err("from and to are the same frame".into());
            }
            if self.frame(from).is_none() {
                return Err(format!("unknown frame {from}"));
            }
            if self.frame(to).is_none() {
                return Err(format!("unknown frame {to}"));
            }
            if self.connection(id).is_some() {
                return Err(format!("connection {id} already exists"));
            }
            Ok(())
        };
        if let Err(e) = check() {
            self.counters.denied += 1;
            return Err(e);
        }

        let fp = match self.alloc_user_port(from, from_port, &HashSet::new()) {
            Ok(p) => p,
            Err(e) => {
                self.counters.denied += 1;
                return Err(e);
            }
        };
        let tp = match self.alloc_user_port(to, to_port, &HashSet::new()) {
            Ok(p) => p,
            Err(e) => {
                self.counters.denied += 1;
                return Err(e);
            }
        };

        let plan = self
            .plan_direct(from, to)
            .or_else(|| self.plan_via(from, to, 1))
            .or_else(|| self.plan_via(from, to, 2));

        let Some(plan) = plan else {
            self.counters.denied += 1;
            return Err("no capacity: no direct trunk, no free casters, no via path".into());
        };

        let hops = self.commit(&plan, id);
        let hops_len = hops.len();
        let kind = if hops.len() == 1 { RouteKind::Direct } else { RouteKind::Via };
        let now = util::now_unix();
        let conn = Connection {
            id: id.to_string(),
            who: who.to_string(),
            from_frame: from.to_string(),
            from_port: fp,
            to_frame: to.to_string(),
            to_port: tp,
            kind,
            hops,
            granted_at: util::iso(now),
            granted_unix: now,
            granted_sim: sim_now,
            why: why.map(String::from),
            where_: where_.map(String::from),
            origin: origin.to_string(),
            expires_at_sim,
            gpio_sent: 0,
            hop_gains_db: vec![0.0; hops_len],
            muted: false,
            muted_at_sim: None,
            reconnects: 0,
            last_used_sim: sim_now,
            latched: false,
            listen: false,
        };
        self.counters.granted += 1;
        if kind == RouteKind::Via {
            self.counters.granted_via += 1;
        }
        self.touch(from, who, id, sim_now);
        self.touch(to, who, id, sim_now);
        self.connections.push(conn.clone());
        Ok(conn)
    }

    pub(super) fn commit(&mut self, plan: &Plan, conn_id: &str) -> Vec<Hop> {
        let mut hops = Vec::with_capacity(plan.steps.len());
        for (x, y, existing) in &plan.steps {
            let trunk_id = match existing {
                Some(id) => id.clone(),
                None => self.create_trunk(x, y),
            };
            if let Some(t) = self.trunks.iter_mut().find(|t| t.id == trunk_id) {
                t.connections.push(conn_id.to_string());
            }
            self.trunks_changed();
            hops.push(Hop { trunk: trunk_id, from: x.clone(), to: y.clone() });
        }
        hops
    }

    pub(super) fn create_trunk(&mut self, x: &str, y: &str) -> String {
        let a_caster = self.free_caster_indices(x)[0];
        let b_caster = self.free_caster_indices(y)[0];
        let id = format!("trunk-{:05}", self.next_trunk);
        self.next_trunk += 1;
        self.trunks_changed();
        self.trunks.push(Trunk {
            id: id.clone(),
            a_frame: x.to_string(),
            a_caster,
            b_frame: y.to_string(),
            b_caster,
            capacity: self.shape.channels_per_trunk,
            connections: Vec::new(),
            created_at: util::now_iso(),
            gain_a_db: 0.0,
            gain_b_db: 0.0,
        });
        id
    }

    /// Release a connection. Trunks left with no channels in use are torn
    /// down so their casters become free again.
    pub fn release(&mut self, conn_id: &str) -> Option<Connection> {
        let pos = self.connections.iter().position(|c| c.id == conn_id)?;
        let conn = self.connections.remove(pos);
        for t in &mut self.trunks {
            t.connections.retain(|c| c != conn_id);
        }
        self.trunks.retain(|t| !t.connections.is_empty());
        self.trunks_changed();
        self.counters.released += 1;
        Some(conn)
    }

    /// Simulated-clock expiries: a call whose hold ran out is *parked*,
    /// connected but muted, until the next round-robin sweep. Returns the
    /// ids just parked.
    pub fn expire(&mut self, now: f64) -> Vec<String> {
        let mut parked = Vec::new();
        for c in &mut self.connections {
            if !c.muted && !c.latched && c.expires_at_sim.is_some_and(|t| t <= now) {
                c.muted = true;
                c.muted_at_sim = Some(now);
                parked.push(c.id.clone());
            }
        }
        parked
    }

    /// A parked line between the same two frames, if there is one.
    pub fn find_parked(&self, from: &str, to: &str) -> Option<String> {
        self.connections
            .iter()
            .find(|c| c.muted && ((c.from_frame == from && c.to_frame == to) || (c.from_frame == to && c.to_frame == from)))
            .map(|c| c.id.clone())
    }

    /// Pick a parked line up again: unmuted, lease reset, hold extended.
    pub fn unmute(&mut self, id: &str, who: &str, now: f64, hold: Option<f64>) -> Option<Connection> {
        let c = self.connections.iter_mut().find(|c| c.id == id)?;
        c.muted = false;
        c.muted_at_sim = None;
        c.reconnects += 1;
        c.last_used_sim = now;
        c.who = who.to_string();
        c.expires_at_sim = hold.map(|h| now + h);
        Some(c.clone())
    }

    /// Lines whose lease ran out: red, "may be dead". Their bandwidth is on
    /// hold: they are parked if not already, and first to be reclaimed.
    #[cfg(test)]
    pub fn red_lines(&self, now: f64, lease: f64) -> Vec<String> {
        self.connections.iter().filter(|c| c.lease_left(now, lease) <= 0.0).map(|c| c.id.clone()).collect()
    }

    /// Park every red line (bandwidth on hold). Returns ids newly parked.
    pub fn hold_red(&mut self, now: f64, lease: f64) -> Vec<String> {
        let mut out = Vec::new();
        for c in &mut self.connections {
            if !c.muted && !c.latched && c.lease_left(now, lease) <= 0.0 {
                c.muted = true;
                c.muted_at_sim = Some(now);
                out.push(c.id.clone());
            }
        }
        out
    }

    /// The round-robin sweep: release lines parked since before `since`.
    pub fn sweep(&mut self, since: f64) -> Vec<Connection> {
        let due: Vec<String> = self
            .connections
            .iter()
            .filter(|c| c.muted && !c.latched && c.muted_at_sim.is_some_and(|t| t <= since))
            .map(|c| c.id.clone())
            .collect();
        due.iter().filter_map(|id| self.release(id)).collect()
    }

    /// First priority to be reclaimed: release the longest-dead red line
    /// touching either frame so a new call can have its bandwidth.
    pub fn reclaim_for(&mut self, from: &str, to: &str, now: f64, lease: f64) -> Option<Connection> {
        let mut red: Vec<&Connection> = self
            .connections
            .iter()
            .filter(|c| !c.latched && c.lease_left(now, lease) <= 0.0)
            .filter(|c| [&c.from_frame, &c.to_frame].iter().any(|f| *f == from || *f == to) || c.hops.iter().any(|h| h.from == from || h.to == to))
            .collect();
        red.sort_by(|a, b| a.last_used_sim.partial_cmp(&b.last_used_sim).unwrap_or(std::cmp::Ordering::Equal));
        let id = red.first().map(|c| c.id.clone())?;
        self.release(&id)
    }

    /// Release everything (the daily reset). Returns what was released.
    pub fn release_all(&mut self) -> Vec<Connection> {
        let ids: Vec<String> = self.connections.iter().map(|c| c.id.clone()).collect();
        ids.iter().filter_map(|id| self.release(id)).collect()
    }

    // ----------------------------------------------------------------------
    // Cross-check: every connection verifies itself against the trunks.
    // ----------------------------------------------------------------------

    pub fn crosscheck(&self) -> CrossCheck {
        let mut cc = CrossCheck::default();
        let by_id: BTreeMap<&str, &Trunk> = self.trunks.iter().map(|t| (t.id.as_str(), t)).collect();
        // Every user port in a conversation, counted once per end.
        let mut ports: HashMap<(&str, usize), usize> = HashMap::new();
        for c in &self.connections {
            *ports.entry((c.from_frame.as_str(), c.from_port)).or_default() += 1;
            *ports.entry((c.to_frame.as_str(), c.to_port)).or_default() += 1;
        }

        for c in &self.connections {
            cc.checked += 1;
            let mut problems = Vec::new();

            if c.hops.is_empty() {
                problems.push("no hops".to_string());
            }
            if c.hops.first().map(|h| h.from.as_str()) != Some(c.from_frame.as_str()) {
                problems.push("first hop does not start at from_frame".into());
            }
            if c.hops.last().map(|h| h.to.as_str()) != Some(c.to_frame.as_str()) {
                problems.push("last hop does not end at to_frame".into());
            }
            for w in c.hops.windows(2) {
                if w[0].to != w[1].from {
                    problems.push(format!("hop chain broken at {}", w[0].to));
                }
            }
            for h in &c.hops {
                match by_id.get(h.trunk.as_str()) {
                    None => problems.push(format!("trunk {} missing", h.trunk)),
                    Some(t) => {
                        if !t.joins(&h.from, &h.to) {
                            problems.push(format!("trunk {} does not join {}-{}", t.id, h.from, h.to));
                        }
                        if !t.connections.iter().any(|x| x == &c.id) {
                            problems.push(format!("trunk {} does not list this connection", t.id));
                        }
                        if t.used() > t.capacity {
                            problems.push(format!("trunk {} over capacity", t.id));
                        }
                    }
                }
            }
            // The same user port must not be in two conversations.
            let clash = ports[&(c.from_frame.as_str(), c.from_port)] > 1 || ports[&(c.to_frame.as_str(), c.to_port)] > 1;
            if clash {
                problems.push("user port shared with another connection".into());
            }
            if problems.is_empty() {
                cc.ok += 1;
            } else {
                cc.failures.push(format!("{}: {}", c.id, problems.join("; ")));
            }
        }

        let live: HashSet<&str> = self.connections.iter().map(|c| c.id.as_str()).collect();
        let mut bound: HashMap<(String, usize), &str> = HashMap::new();
        for t in &self.trunks {
            for cid in &t.connections {
                if !live.contains(cid.as_str()) {
                    cc.failures.push(format!("{}: trunk lists dead connection {cid}", t.id));
                }
            }
            for (f, cidx) in [(&t.a_frame, t.a_caster), (&t.b_frame, t.b_caster)] {
                if let Some(other) = bound.insert((f.clone(), cidx), &t.id) {
                    cc.failures.push(format!("{}: caster {f}#{cidx} also bound by {other}", t.id));
                }
            }
        }
        cc
    }
}
