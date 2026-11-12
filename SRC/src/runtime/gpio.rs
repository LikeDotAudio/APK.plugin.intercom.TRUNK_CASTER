//! GPIO through the trunk caster.
//!
//! Part of `impl Runtime`; the struct and its fields live in `runtime.rs`.

use super::*;

impl Runtime {
    // ----------------------------------------------------------------------
    // GPIO through the trunk caster
    // ----------------------------------------------------------------------

    /// A GPIO command rides the call's trunks and does what its pin means:
    /// 1 blink panel, 2 check lights, 3 set latch, 4 set listen, 5 unset
    /// latch, 6 clear, 7 last caller, 8 ping.
    pub fn gpio(&mut self, cmd: GpioCommand) -> Result<GpioEvent, String> {
        let cid = cmd.connection.clone().ok_or("gpio needs a connection id")?;
        let sim_now = self.sim_time;
        let lease = self.fader.lease_seconds;
        let function = cmd.function.unwrap_or_else(|| GpioFunction::from_pin(cmd.pin));
        let conn = self.state.connections.iter_mut().find(|c| c.id == cid).ok_or_else(|| format!("no live connection {cid}"))?;
        let simulated = conn.origin == "simulator";
        conn.gpio_sent += 1;
        // Using the line resets its green lease.
        conn.last_used_sim = sim_now;
        let (from, to) = (conn.from_frame.clone(), conn.to_frame.clone());
        let path: Vec<String> = std::iter::once(conn.from_frame.clone()).chain(conn.hops.iter().map(|h| h.to.clone())).collect();
        let trunks: Vec<String> = conn.hops.iter().map(|h| h.trunk.clone()).collect();
        let who = conn.who.clone();

        // Do what the key does.
        let result = match function {
            GpioFunction::SetLatch => {
                conn.latched = cmd.state;
                if cmd.state {
                    conn.muted = false;
                    conn.muted_at_sim = None;
                }
                serde_json::json!({ "latched": conn.latched, "listen": conn.listen })
            }
            GpioFunction::UnsetLatch => {
                conn.latched = false;
                serde_json::json!({ "latched": false, "listen": conn.listen })
            }
            GpioFunction::SetListen => {
                conn.listen = cmd.state;
                serde_json::json!({ "latched": conn.latched, "listen": conn.listen })
            }
            GpioFunction::Clear => {
                conn.latched = false;
                conn.listen = false;
                conn.muted = false;
                conn.muted_at_sim = None;
                serde_json::json!({ "latched": false, "listen": false, "cleared": true })
            }
            _ => serde_json::Value::Null,
        };
        let result = match function {
            GpioFunction::BlinkPanel => {
                let until = Instant::now() + Duration::from_secs(4);
                self.blinks.insert(from.clone(), until);
                self.blinks.insert(to.clone(), until);
                serde_json::json!({ "blinking": [from, to] })
            }
            GpioFunction::CheckLights => {
                let st = &self.state;
                let light = |f: &str| {
                    let live = st.connections.iter().filter(|c| c.from_frame == f || c.to_frame == f).count();
                    let parked = st.connections.iter().filter(|c| (c.from_frame == f || c.to_frame == f) && c.muted).count();
                    let red = st.connections.iter().any(|c| (c.from_frame == f || c.to_frame == f) && c.lease_left(sim_now, lease) <= 0.0);
                    serde_json::json!({ "frame": f, "live": live, "parked": parked, "red": red, "state": if red { "red" } else if live > 0 && parked == live { "parked" } else if live > 0 { "on" } else { "off" },
                        "last_caller": st.last_activity.get(f).map(|a| a.who.clone()), "simulator": self.remotes.frames.get(f).map(|r| r.connected) })
                };
                serde_json::json!({ "lights": path.iter().map(|f| light(f)).collect::<Vec<_>>() })
            }
            GpioFunction::LastCaller => {
                let st = &self.state;
                serde_json::json!({
                    "last_caller": path.iter().map(|f| serde_json::json!({ "frame": f, "who": st.last_activity.get(f).map(|a| a.who.clone()), "at": st.last_activity.get(f).map(|a| a.at.clone()) })).collect::<Vec<_>>()
                })
            }
            _ => result,
        };

        self.gpio_seq += 1;
        let ev = GpioEvent {
            seq: self.gpio_seq,
            at: util::now_iso(),
            sim_time: Some(self.sim_time),
            connection: cid,
            who,
            pin: cmd.pin,
            state: cmd.state,
            from_frame: from,
            to_frame: to,
            path,
            trunks,
            note: cmd.note,
            function: Some(function),
            result: if result.is_null() { None } else { Some(result) },
        };
        if !simulated
            && let Ok(j) = serde_json::to_string(&ev) {
                let _ = util::append_line_capped(&self.layout.gpio_log(), &j, util::LOG_CAP);
            }
        self.recent_gpio.push_back(ev.clone());
        if self.recent_gpio.len() > 200 {
            self.recent_gpio.pop_front();
        }
        if !simulated {
            self.note(format!(
                "gpio pin {} {} ({}) on {} rode {} -> {} via {}",
                ev.pin,
                if ev.state { "CLOSE" } else { "OPEN" },
                function.label(),
                ev.connection,
                ev.from_frame,
                ev.to_frame,
                ev.trunks.join(",")
            ));
        }
        self.dirty = true;
        Ok(ev)
    }
}
