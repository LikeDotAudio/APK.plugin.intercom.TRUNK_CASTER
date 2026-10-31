// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The 21 verbs of `trunk/outgoing/command`, answered on `trunk/incoming/result`.
//!
//! Each verb is one POST route of the old runtime (`RUST-RUNTIME/src/http.rs`),
//! doing what that route did against the same `Runtime` method. The envelope
//! and every argument were already checked by `apkaudio_contracts::trunk::
//! parse_command`, so here an argument is only turned into the SDK struct the
//! method takes. Two arguments were renamed by the contract so they could not
//! collide with the envelope's `id`: `release {connection}` and
//! `cancel_booking {booking}`; `fader_preset` takes `preset`.

use apkaudio_contracts::trunk::{self, Command, STATUS_DONE, STATUS_ERROR, STATUS_REFUSED};
use serde_json::{Map, Value};

use crate::runtime::Runtime;
use crate::sdk::*;

/// What a verb came to: (status, detail, the verb's own document).
pub type Outcome = (&'static str, String, Option<Value>);

fn done(detail: impl Into<String>, doc: Option<Value>) -> Outcome {
    (STATUS_DONE, detail.into(), doc)
}

fn refused(detail: impl Into<String>) -> Outcome {
    (STATUS_REFUSED, detail.into(), None)
}

fn error(detail: impl Into<String>) -> Outcome {
    (STATUS_ERROR, detail.into(), None)
}

/// The args as the SDK struct a method takes.
fn args_as<T: serde::de::DeserializeOwned>(args: &Map<String, Value>) -> Result<T, String> {
    serde_json::from_value(Value::Object(args.clone())).map_err(|e| e.to_string())
}

fn s<'a>(args: &'a Map<String, Value>, k: &str) -> &'a str {
    args.get(k).and_then(Value::as_str).unwrap_or("")
}

fn to_value<T: serde::Serialize>(t: &T) -> Option<Value> {
    serde_json::to_value(t).ok()
}

/// Run one command against the runtime.
pub fn handle(rt: &mut Runtime, cmd: &Command) -> Outcome {
    let a = &cmd.args;
    let outcome = match cmd.verb.as_str() {
        "connect" => match args_as::<Request>(a) {
            Ok(mut req) => {
                req.id = Some(cmd.id.clone());
                let reply = rt.handle_request(req, "bus");
                let detail = match reply.status {
                    ReplyStatus::Granted => format!("granted {}", cmd.id),
                    ReplyStatus::Released => format!("released {}", cmd.id),
                    ReplyStatus::Denied => format!("denied: {}", reply.reason.clone().unwrap_or_default()),
                };
                // A denial is the caster's answer, not a broken request.
                done(detail, to_value(&reply))
            }
            Err(e) => refused(format!("bad connect: {e}")),
        },
        "release" => {
            let reply = rt.release(s(a, "connection"));
            if reply.status == ReplyStatus::Released {
                done(format!("released {}", s(a, "connection")), to_value(&reply))
            } else {
                refused(format!("no connection {}", s(a, "connection")))
            }
        }
        "rename" => match args_as::<Rename>(a) {
            Ok(r) => match rt.rename(r) {
                Ok(d) => done(format!("renamed; {} dispatch(es)", d.len()), to_value(&d)),
                Err(e) => refused(e),
            },
            Err(e) => refused(format!("bad rename: {e}")),
        },
        "book" => match args_as::<crate::bookings::BookingAsk>(a) {
            Ok(ask) => match rt.book(ask) {
                Ok(b) => done(format!("booked {}", b.id), to_value(&b)),
                Err(e) => refused(e),
            },
            Err(e) => refused(format!("bad booking: {e}")),
        },
        "cancel_booking" => match rt.cancel_booking(s(a, "booking")) {
            Ok(()) => done(format!("cancelled {}", s(a, "booking")), None),
            Err(e) => refused(e),
        },
        "crosspoint_reset" => {
            rt.pref("crosspoint-reset", None, serde_json::json!({}));
            match rt.crosspoints.reset() {
                Ok(()) => {
                    rt.mark_dirty();
                    done("crosspoint log reset", None)
                }
                Err(e) => error(e.to_string()),
            }
        }
        "crosspoint_settings" => match args_as::<CrosspointSettings>(a) {
            Ok(st) => {
                rt.pref("crosspoint-settings", None, Value::Object(a.clone()));
                match rt.crosspoints.set_settings(st) {
                    Ok(()) => {
                        rt.mark_dirty();
                        done("crosspoint settings set", to_value(&rt.crosspoints.settings))
                    }
                    Err(e) => error(e.to_string()),
                }
            }
            Err(e) => refused(format!("bad settings: {e}")),
        },
        "fader" => match args_as::<Fader>(a) {
            Ok(f) => match rt.set_fader(f) {
                Ok(()) => done("fader set", to_value(&rt.fader)),
                Err(e) => error(e.to_string()),
            },
            Err(e) => refused(format!("bad fader: {e}")),
        },
        "fader_preset" => match rt.apply_preset(s(a, "preset")) {
            Ok(f) => done(format!("preset {}", s(a, "preset")), to_value(&f)),
            Err(e) => refused(e),
        },
        "fader_quick" => {
            let speed = a.get("speed").and_then(Value::as_f64);
            let running = a.get("running").and_then(Value::as_bool);
            match rt.quick_fader(speed, running) {
                Ok(f) => done("fader quick set", to_value(&f)),
                Err(e) => error(e.to_string()),
            }
        }
        "clock" => {
            let h = a.get("hour").and_then(Value::as_f64).unwrap_or(0.0);
            rt.set_clock_hour(h);
            done(format!("clock {}", rt.clock()), to_value(&rt.status()))
        }
        "gain" => match args_as::<GainSet>(a) {
            Ok(g) => match rt.set_gain(g) {
                Ok(ev) => done(format!("gain {:+.1} dB (was {:+.1})", ev.set.db, ev.was_db), to_value(&ev)),
                Err(e) => refused(e),
            },
            Err(e) => refused(format!("bad gain: {e}")),
        },
        "taps_unity" => match args_as::<TapsUnity>(a) {
            Ok(u) => match rt.taps_unity(u) {
                Ok(r) => done("taps at unity", to_value(&r)),
                Err(e) => refused(e),
            },
            Err(e) => refused(format!("bad unity: {e}")),
        },
        "relay_bind" => match args_as::<RelayBinding>(a) {
            Ok(b) => match rt.relay_bind(b) {
                Ok(b) => done(format!("bound {}/{}", b.matrix, b.port), to_value(&b)),
                Err(e) => refused(e),
            },
            Err(e) => refused(format!("bad binding: {e}")),
        },
        "relay_unbind" => {
            let port = a.get("port").and_then(Value::as_u64).unwrap_or(0) as usize;
            match rt.relay_unbind(s(a, "matrix"), port) {
                Ok(()) => done(format!("unbound {}/{port}", s(a, "matrix")), None),
                Err(e) => refused(e),
            }
        }
        "relay_event" => match args_as::<RelayEvent>(a) {
            Ok(ev) => {
                let ev = rt.relay_event(ev);
                done(format!("relay event #{}", ev.seq), to_value(&ev))
            }
            Err(e) => refused(format!("bad event: {e}")),
        },
        "gpio" => match args_as::<GpioCommand>(a) {
            Ok(g) => match rt.gpio(g) {
                Ok(ev) => done(format!("gpio pin {} sent", ev.pin), to_value(&ev)),
                Err(e) => refused(e),
            },
            Err(e) => refused(format!("bad gpio: {e}")),
        },
        "panel_seek" => match args_as::<PanelSeek>(a) {
            Ok(seek) => {
                let offer = rt.seek_http(seek);
                done(format!("{} allowed trunk(s)", offer.allowed_trunks.len()), to_value(&offer))
            }
            Err(e) => refused(format!("bad seek: {e}")),
        },
        "capture_start" => {
            let mut c = rt.start_capture(s(a, "note"));
            c.samples.clear();
            done(format!("capture {} started", c.id), to_value(&c))
        }
        "capture_stop" => match rt.stop_capture() {
            Some(mut c) => {
                c.samples.clear();
                done(format!("capture {} stopped", c.id), to_value(&c))
            }
            None => refused("no capture in progress"),
        },
        "globe_config" => match args_as::<GlobeConfig>(a) {
            Ok(g) => match rt.set_globe(g) {
                Ok(g) => done("globe configured", to_value(&g)),
                Err(e) => error(e.to_string()),
            },
            Err(e) => refused(format!("bad globe config: {e}")),
        },
        // parse_command already refused anything else.
        other => refused(format!("unknown verb {other}")),
    };
    if outcome.0 == STATUS_DONE {
        rt.mark_dirty();
        let _ = rt.persist();
    }
    outcome
}

/// One body off `trunk/outgoing/command` → the result payload to publish.
pub fn answer(rt: &mut Runtime, payload: &[u8]) -> String {
    match trunk::parse_command(payload) {
        Ok(cmd) => {
            let (status, detail, doc) = handle(rt, &cmd);
            trunk::result(Some(&cmd.id), Some(&cmd.verb), status, &detail, doc)
        }
        Err(refusal) => trunk::result(refusal.id.as_deref(), None, STATUS_REFUSED, &refusal.reason, None),
    }
}
