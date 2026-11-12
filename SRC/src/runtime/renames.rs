//! Renames: the port takes the caller's name, and every vendor that implements the frame's protocol is told in its own transport.
//!
//! Part of `impl Runtime`; the struct and its fields live in `runtime.rs`.

use super::*;

impl Runtime {
    // ----------------------------------------------------------------------
    // Renames: the port takes the caller's name, and every vendor that
    // implements the frame's protocol is told in its own transport.
    // ----------------------------------------------------------------------

    /// Give a port a label (full name plus its 6/8/16 cuts). Logs an event
    /// when the name is longer than a 6- or 8-character panel shows, then
    /// tells every vendor in its own transport.
    pub fn set_port_label(&mut self, frame: &str, port: usize, label: Label, connection: Option<&str>, origin: &str) -> Vec<RenameDispatch> {
        let name = label.full.clone();
        let unchanged = self.state.label_of(frame, port) == Some(&label);
        let old = self.state.set_label(frame, port, label.clone());
        if unchanged {
            return Vec::new();
        }
        // Simulated callers all have long names; logging them would only
        // fill the disk. Real callers' long names are the point.
        if (label.over6 || label.over8) && origin != "simulator" {
            self.label_seq += 1;
            let ev = LabelEvent {
                seq: self.label_seq,
                at: util::now_iso(),
                frame: frame.into(),
                port: user_port(port),
                over: match (label.over6, label.over8) {
                    (true, true) => "over6,over8".into(),
                    (true, false) => "over6".into(),
                    _ => "over8".into(),
                },
                label: label.clone(),
                connection: connection.map(String::from),
                origin: origin.into(),
            };
            if let Ok(j) = serde_json::to_string(&ev) {
                let _ = util::append_line_capped(&self.layout.label_events(), &j, util::LOG_CAP);
            }
            if origin != "simulator" {
                self.note(format!(
                    "label \"{}\" is {} chars: shows as \"{}\" on 6, \"{}\" on 8, \"{}\" on 16",
                    label.full, label.chars, label.l6, label.l8, label.l16
                ));
            }
            self.recent_labels.push_back(ev);
            if self.recent_labels.len() > 200 {
                self.recent_labels.pop_front();
            }
        }
        let name = name.as_str();
        self.dispatch_rename(frame, port, name, old, connection, origin == "simulator")
    }

    pub(super) fn dispatch_rename(&mut self, frame: &str, port: usize, name: &str, old: Option<String>, connection: Option<&str>, simulated: bool) -> Vec<RenameDispatch> {
        let vendors: Vec<String> = self.state.frame(frame).map(|f| f.implemented_by.clone()).unwrap_or_default();
        let now = util::now_iso();
        let port_label = user_port(port);
        let mut out = Vec::new();
        let mut sdk_vendors = Vec::new();

        for vendor in vendors {
            let Some(t) = self.policy.for_vendor(&vendor).cloned() else { continue };
            match t.transport.as_str() {
                "snmp" => {
                    self.rename_seq += 1;
                    let oid = format!("{}.{}", t.oid.clone().unwrap_or_else(|| "1.3.6.1.4.1.99999.1.2.1.3".into()), port + 1);
                    let community = t.community.clone().unwrap_or_else(|| "private".into());
                    let pdu = snmp::set_request(&community, &oid, name, (self.rename_seq % i32::MAX as u64) as i32);
                    let (payload_hex, mut detail) = match &pdu {
                        Some(p) => (
                            Some(snmp::hex(p)),
                            format!("SNMP v{} SET {oid} = \"{name}\" (community {community}, {} bytes)", t.version.clone().unwrap_or_else(|| "2c".into()), p.len()),
                        ),
                        None => (None, format!("SNMP SET not built: bad OID {oid}")),
                    };
                    let mut sent = false;
                    match (&t.target, &pdu) {
                        (Some(target), Some(p)) => match snmp::send(target, t.port.unwrap_or(161), p) {
                            Ok(n) => {
                                sent = true;
                                detail.push_str(&format!(" -> sent {n} bytes to {target}"));
                            }
                            Err(e) => detail.push_str(&format!(" -> send to {target} failed: {e}")),
                        },
                        (None, _) => detail.push_str(" -> not sent: no target in vendor-policy.json"),
                        _ => {}
                    }
                    if let Some(n) = &t.note {
                        detail.push_str(&format!(" [{n}]"));
                    }
                    out.push(RenameDispatch {
                        seq: self.rename_seq,
                        at: now.clone(),
                        frame: frame.into(),
                        port: port_label.clone(),
                        old_name: old.clone(),
                        new_name: name.into(),
                        vendor,
                        transport: "snmp".into(),
                        detail,
                        payload_hex,
                        target: t.target.clone(),
                        sent,
                        connection: connection.map(String::from),
                    });
                }
                "native" => {
                    self.rename_seq += 1;
                    out.push(RenameDispatch {
                        seq: self.rename_seq,
                        at: now.clone(),
                        frame: frame.into(),
                        port: port_label.clone(),
                        old_name: old.clone(),
                        new_name: name.into(),
                        vendor,
                        transport: "native".into(),
                        detail: format!("vendor API not wired yet{}", t.note.map(|n| format!(" [{n}]")).unwrap_or_default()),
                        payload_hex: None,
                        target: t.target.clone(),
                        sent: false,
                        connection: connection.map(String::from),
                    });
                }
                _ => sdk_vendors.push(vendor),
            }
        }
        if !sdk_vendors.is_empty() || out.is_empty() {
            self.rename_seq += 1;
            out.push(RenameDispatch {
                seq: self.rename_seq,
                at: now.clone(),
                frame: frame.into(),
                port: port_label.clone(),
                old_name: old.clone(),
                new_name: name.into(),
                vendor: sdk_vendors.join(", "),
                transport: "sdk".into(),
                detail: "kept in Trunk-Caster: shown in the frame's advertisement and Ward-Beck lines".into(),
                payload_hex: None,
                target: None,
                sent: true,
                connection: connection.map(String::from),
            });
        }

        // Simulated callers rename ports thousands of times an hour; only
        // real renames are worth a line on disk (all stay in memory).
        if !simulated {
            for d in &out {
                if let Ok(j) = serde_json::to_string(d) {
                    let _ = util::append_line_capped(&self.layout.renames_log(), &j, util::LOG_CAP);
                }
            }
        }
        for d in &out {
            self.recent_renames.push_back(d.clone());
        }
        while self.recent_renames.len() > 200 {
            self.recent_renames.pop_front();
        }
        self.dirty = true;
        out
    }

    /// Manual rename from the API, with optional explicit 6/8/16 cuts.
    pub fn rename(&mut self, r: Rename) -> Result<Vec<RenameDispatch>, String> {
        if self.state.frame(&r.frame).is_none() {
            return Err(format!("unknown frame {}", r.frame));
        }
        if r.port >= self.state.user_ports_of(&r.frame) {
            return Err(format!("{} has no user port {}", r.frame, r.port));
        }
        let label = Label::with_overrides(r.name.trim(), r.l6.as_deref(), r.l8.as_deref(), r.l16.as_deref());
        self.pref("rename", None, serde_json::to_value(&r).unwrap_or_default());
        let d = self.set_port_label(&r.frame, r.port, label.clone(), None, "http");
        self.note(format!("renamed {}:{} to \"{}\" [{} | {} | {}] ({} dispatch(es))", r.frame, user_port(r.port), label.full, label.l6, label.l8, label.l16, d.len()));
        // Relay ports keep their names in relay.json too.
        if let Some(m) = self.relay.matrices.iter_mut().find(|m| m.id == r.frame) {
            m.port_names.insert(user_port(r.port), label.full.clone());
            let _ = crate::relay::save_config(&self.layout, &self.relay);
        }
        Ok(d)
    }
}
