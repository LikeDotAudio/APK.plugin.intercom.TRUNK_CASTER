//! Volume at multiple points, and the local sound card relay (bindings and events from the VU meters).
//!
//! Part of `impl Runtime`; the struct and its fields live in `runtime.rs`.

use super::*;

impl Runtime {
    // ----------------------------------------------------------------------
    // Volume at multiple points
    // ----------------------------------------------------------------------

    /// `GET /api/taps`: the TAPS and Mixes mixer, a strip per connected frame
    /// and a fader per closed crosspoint.
    pub fn taps(&self) -> crate::sdk::Taps {
        let mut by_frame: BTreeMap<&str, Vec<&crate::sdk::Crosspoint>> = BTreeMap::new();
        for x in &self.crosspoints.current {
            by_frame.entry(x.frame.as_str()).or_default().push(x);
        }
        let voices = self.voices.lock().unwrap_or_else(|e| e.into_inner());
        let who = self.who_by_connection();
        let strips: Vec<crate::sdk::TapStrip> = by_frame.into_iter().map(|(frame, xs)| self.tap_strip_of(frame, xs, &voices, &who)).collect();
        crate::sdk::Taps {
            frames: strips.len(),
            crosspoints: strips.iter().map(|s| s.faders.len()).sum(),
            trimmed: self.state.xp_gains.len(),
            strips,
        }
    }

    /// `GET /api/taps/<frame>`; None for an unknown frame.
    pub fn tap_strip(&self, frame: &str) -> Option<crate::sdk::TapStrip> {
        self.state.frame(frame)?;
        let xs: Vec<&crate::sdk::Crosspoint> = self.crosspoints.current.iter().filter(|x| x.frame == frame).collect();
        let voices = self.voices.lock().unwrap_or_else(|e| e.into_inner());
        Some(self.tap_strip_of(frame, xs, &voices, &self.who_by_connection()))
    }

    /// Every frame's tap strip, in frame order: `tap_strip` for each frame,
    /// with the crosspoints grouped and the connections indexed once
    /// (ROAD-3469; per frame it rescanned every crosspoint and, per
    /// crosspoint, every connection).
    pub fn tap_strips(&self) -> Vec<(String, crate::sdk::TapStrip)> {
        let mut by_frame: HashMap<&str, Vec<&crate::sdk::Crosspoint>> = HashMap::new();
        for x in &self.crosspoints.current {
            by_frame.entry(x.frame.as_str()).or_default().push(x);
        }
        let voices = self.voices.lock().unwrap_or_else(|e| e.into_inner());
        let who = self.who_by_connection();
        self.state
            .frames
            .iter()
            .map(|f| {
                let xs = by_frame.get(f.id.as_str()).cloned().unwrap_or_default();
                (f.id.clone(), self.tap_strip_of(&f.id, xs, &voices, &who))
            })
            .collect()
    }

    /// Who holds each connection (the first connection of an id, as `State::connection` finds it).
    pub(super) fn who_by_connection(&self) -> HashMap<&str, &str> {
        let mut m = HashMap::with_capacity(self.state.connections.len());
        for c in &self.state.connections {
            m.entry(c.id.as_str()).or_insert(c.who.as_str());
        }
        m
    }

    pub(super) fn tap_strip_of(&self, frame: &str, mut xs: Vec<&crate::sdk::Crosspoint>, voices: &crate::voices::Voices, who: &HashMap<&str, &str>) -> crate::sdk::TapStrip {
        xs.sort_by(|a, b| (&a.input, &a.output, &a.connection).cmp(&(&b.input, &b.output, &b.connection)));
        let f = self.state.frame(frame);
        let site = f.map(|f| f.site.clone()).unwrap_or_default();
        crate::sdk::TapStrip {
            frame: frame.into(),
            protocol: f.map(|f| f.protocol.clone()).unwrap_or_default(),
            vendor: f.and_then(|f| f.badge.as_ref()).map(|b| b.vendor.clone()).unwrap_or_default(),
            accent: crate::sdk::voice::accent_of(f.and_then(|f| f.country.as_deref()).unwrap_or(""), &site, frame),
            site,
            kbps: voices.frame_kbps(frame),
            faders: xs
                .into_iter()
                .map(|x| crate::sdk::TapFader {
                    input: x.input.clone(),
                    output: x.output.clone(),
                    connection: x.connection.clone(),
                    who: who.get(x.connection.as_str()).map(|w| w.to_string()).unwrap_or_default(),
                    db: self.state.xp_gain_db(frame, &x.input, &x.output),
                })
                .collect(),
        }
    }

    /// `POST /api/taps/unity`: every crosspoint off unity (of one frame, or
    /// all) back to 0 dB, each change logged like any other gain.
    pub fn taps_unity(&mut self, u: crate::sdk::TapsUnity) -> Result<crate::sdk::TapsUnityResult, String> {
        if let Some(f) = &u.frame
            && self.state.frame(f).is_none() {
                return Err(format!("no frame {f}"));
            }
        let keys: Vec<(String, String, String)> = self
            .state
            .xp_gains
            .keys()
            .filter_map(|k| {
                let mut p = k.splitn(3, '|');
                Some((p.next()?.to_string(), p.next()?.to_string(), p.next()?.to_string()))
            })
            .filter(|(f, _, _)| u.frame.as_ref().is_none_or(|w| w == f))
            .collect();
        for (frame, input, output) in &keys {
            self.set_gain(GainSet {
                frame: Some(frame.clone()),
                input: Some(input.clone()),
                output: Some(output.clone()),
                trunk: None,
                end: None,
                connection: None,
                hop: None,
                db: 0.0,
                who: u.who.clone().or_else(|| Some("taps unity".into())),
            })?;
        }
        Ok(crate::sdk::TapsUnityResult { reset: keys.len() })
    }

    pub fn set_gain(&mut self, set: GainSet) -> Result<GainEvent, String> {
        let xp = match (&set.frame, &set.input, &set.output) {
            (Some(f), Some(i), Some(o)) => Some((f.clone(), i.clone(), o.clone())),
            _ => None,
        };
        let was = match (&set.trunk, &set.connection, &xp) {
            (Some(t), _, _) => self.state.set_trunk_gain(t, set.end.as_deref().unwrap_or("a"), set.db)?,
            (None, Some(c), _) => self.state.set_hop_gain(c, set.hop.unwrap_or(0), set.db)?,
            (None, None, Some((f, i, o))) => self.state.set_xp_gain(f, i, o, set.db)?,
            (None, None, None) => return Err("give trunk+end, connection+hop or frame+input+output".into()),
        };
        // Report the total along every call touched.
        let affected: Vec<Connection> = match (&set.trunk, &set.connection, &xp) {
            (Some(t), _, _) => self.state.connections.iter().filter(|c| c.hops.iter().any(|h| &h.trunk == t)).cloned().collect(),
            (None, Some(cid), _) => self.state.connection(cid).cloned().into_iter().collect(),
            (None, None, Some((f, i, o))) => self
                .crosspoints
                .current
                .iter()
                .filter(|x| &x.frame == f && &x.input == i && &x.output == o)
                .filter_map(|x| self.state.connection(&x.connection).cloned())
                .collect(),
            _ => Vec::new(),
        };
        let path_gain_db = affected.iter().map(|c| (c.id.clone(), self.state.path_gain_db(c))).collect();
        self.gain_seq += 1;
        self.pref("gain", set.who.as_deref(), serde_json::to_value(&set).unwrap_or_default());
        let ev = GainEvent { seq: self.gain_seq, at: util::now_iso(), set: set.clone(), was_db: was, path_gain_db };
        if let Ok(j) = serde_json::to_string(&ev) {
            let _ = util::append_line_capped(&self.layout.usage().join("gains.jsonl"), &j, util::LOG_CAP);
        }
        self.note(format!(
            "gain {} -> {:+.1} dB (was {:+.1}) on {}",
            set.who.as_deref().unwrap_or("operator"),
            set.db,
            was,
            set.trunk
                .as_ref()
                .map(|t| format!("{t} end {}", set.end.as_deref().unwrap_or("a")))
                .or_else(|| set.connection.as_ref().map(|c| format!("{c} hop {}", set.hop.unwrap_or(0))))
                .or_else(|| xp.as_ref().map(|(f, i, o)| format!("{f} crosspoint {i} -> {o}")))
                .unwrap_or_default()
        ));
        self.recent_gains.push_back(ev.clone());
        if self.recent_gains.len() > 200 {
            self.recent_gains.pop_front();
        }
        self.dirty = true;
        Ok(ev)
    }

    // ----------------------------------------------------------------------
    // Local sound card relay: bindings and events from the VU meters
    // ----------------------------------------------------------------------

    pub fn relay_bind(&mut self, b: RelayBinding) -> Result<RelayBinding, String> {
        let m = self.relay.matrices.iter_mut().find(|m| m.id == b.matrix).ok_or_else(|| format!("no relay matrix {}", b.matrix))?;
        if b.port >= m.io {
            return Err(format!("{} has {} ports", m.id, m.io));
        }
        let port = user_port(b.port);
        m.bindings.insert(port.clone(), b.clone());
        let pref_value = serde_json::to_value(&b).unwrap_or_default();
        if !m.port_names.contains_key(&port) {
            m.port_names.insert(port.clone(), b.device_label.clone());
        }
        let _ = crate::relay::save_config(&self.layout, &self.relay);
        self.pref("relay-bind", None, pref_value);
        let (matrix, label) = (b.matrix.clone(), b.device_label.clone());
        if self.state.port_name(&matrix, b.port).is_none() {
            self.set_port_label(&matrix, b.port, Label::new(&label), None, "relay");
        }
        self.relay_event(RelayEvent { seq: 0, at: String::new(), kind: "bind".into(), device_label: label, matrix: Some(matrix), port: Some(b.port), peak_dbfs: None, threshold_dbfs: None, note: Some(b.kind.clone()) });
        Ok(b)
    }

    pub fn relay_unbind(&mut self, matrix: &str, port: usize) -> Result<(), String> {
        let m = self.relay.matrices.iter_mut().find(|m| m.id == matrix).ok_or_else(|| format!("no relay matrix {matrix}"))?;
        let removed = m.bindings.remove(&user_port(port));
        let _ = crate::relay::save_config(&self.layout, &self.relay);
        self.pref("relay-unbind", None, serde_json::json!({ "matrix": matrix, "port": port }));
        if let Some(b) = removed {
            self.relay_event(RelayEvent { seq: 0, at: String::new(), kind: "unbind".into(), device_label: b.device_label, matrix: Some(matrix.into()), port: Some(port), peak_dbfs: None, threshold_dbfs: None, note: None });
        }
        Ok(())
    }

    /// Something the VU meters or device list noticed (browser side).
    pub fn relay_event(&mut self, mut ev: RelayEvent) -> RelayEvent {
        self.relay_seq += 1;
        ev.seq = self.relay_seq;
        ev.at = util::now_iso();
        if let Ok(j) = serde_json::to_string(&ev) {
            let _ = util::append_line_capped(&self.layout.relay_events(), &j, util::LOG_CAP);
        }
        if ev.kind == "over" {
            self.note(format!(
                "relay: {} peaked {:+.1} dBFS over {:+.1}{}",
                ev.device_label,
                ev.peak_dbfs.unwrap_or(0.0),
                ev.threshold_dbfs.unwrap_or(self.relay.over_threshold_dbfs),
                ev.matrix.as_ref().map(|m| format!(" on {m}:{}", user_port(ev.port.unwrap_or(0)))).unwrap_or_default()
            ));
        } else {
            self.note(format!("relay: {} {}", ev.kind, ev.device_label));
        }
        self.recent_relay_events.push_back(ev.clone());
        if self.recent_relay_events.len() > 300 {
            self.recent_relay_events.pop_front();
        }
        self.dirty = true;
        ev
    }
}
