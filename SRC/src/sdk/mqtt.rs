// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The MQTT link the ported hub (`wb.rs`) and voice reassembly (`voices.rs`)
//! use, on the APK broker and the `trunk` contract's topics.
//!
//! WAS: Trunk-Caster's own std-only MQTT 3.1.1 client on a private
//! `trunk-caster/<protocol>/<frame>/<leaf>` root. NOW: rumqttc, credentials
//! from `apkaudio_contracts::broker_auth`, and every topic built by
//! `apkaudio_contracts::trunk` (`APK.audio/System/Protocols/trunk_sim/
//! <protocol>/Frame/<frame>/<leaf>`). The interface (`start`, `publish`,
//! `drain`, `stats`) is the old one, so the two callers did not change.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use apkaudio_contracts::trunk;

/// The caster → sim twin of a Ward-Beck line, per frame (contracts 0.6.0; no longer written).
pub fn line_topic(protocol: &str, frame: &str) -> String {
    trunk::line_topic(protocol, frame).map(|t| t.0).unwrap_or_default()
}

/// The caster → sim twins of a protocol's frames, one batch per flush (contracts 0.7.0).
pub fn protocol_line_topic(protocol: &str) -> String {
    trunk::protocol_line_topic(protocol).map(|t| t.0).unwrap_or_default()
}

/// The filter for one protocol-level leaf of every simulator: `…/trunk_sim/+/Frames/<leaf>`.
pub fn protocol_filter(leaf: &str) -> String {
    let all = trunk::sim_wildcard(None).unwrap_or_default();
    format!("{}+/{}/{leaf}", all.trim_end_matches('#'), trunk::PROTOCOL_LEVEL)
}

/// The filter for one leaf (`ack`, `reject`, `voice1`, `voice5`) of every sim frame.
pub fn leaf_filter(leaf: &str) -> String {
    let all = trunk::sim_wildcard(None).unwrap_or_default();
    // `…/trunk_sim/#` → `…/trunk_sim/+/Frame/+/<leaf>`
    format!("{}+/Frame/+/{leaf}", all.trim_end_matches('#'))
}

/// (protocol, frame, leaf) of a `trunk_sim/<p>/Frame/<f>/<leaf>` topic.
pub fn parse_topic(topic: &str) -> Option<(String, String, String)> {
    trunk::parse_sim_topic(topic)
}

/// A connection to the broker that keeps itself up; what arrives on the
/// subscribed filters queues in an inbox the owner drains.
#[derive(Clone)]
pub struct Link {
    pub broker: String,
    client: Option<rumqttc::Client>,
    state: Arc<Mutex<LinkState>>,
}

#[derive(Default)]
struct LinkState {
    connected: bool,
    published: u64,
    received: u64,
    connects: u64,
    inbox: VecDeque<(String, String)>,
}

/// Counters for the caster's status document.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct LinkStats {
    pub broker: String,
    pub connected: bool,
    pub published: u64,
    pub received: u64,
    pub connects: u64,
}

impl Link {
    /// Connect to `broker` (`host:port`) in the background and subscribe to
    /// `filters` on every (re)connect.
    pub fn start(broker: &str, client_id: &str, filters: Vec<String>) -> Link {
        let (host, port) = match broker.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().unwrap_or(1883)),
            None => (broker.to_string(), 1883),
        };
        let mut options = rumqttc::MqttOptions::new(client_id, host, port);
        options.set_keep_alive(Duration::from_secs(30));
        options.set_max_packet_size(1 << 20, 1 << 20);
        if let Some((user, pass)) = apkaudio_contracts::broker_auth::credentials() {
            options.set_credentials(user, pass);
        }
        let (client, mut connection) = rumqttc::Client::new(options, 1024);
        let state = Arc::new(Mutex::new(LinkState::default()));
        let link = Link { broker: broker.to_string(), client: Some(client.clone()), state: state.clone() };
        std::thread::spawn(move || {
            for event in connection.iter() {
                match event {
                    Ok(rumqttc::Event::Incoming(rumqttc::Packet::ConnAck(_))) => {
                        {
                            let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                            st.connected = true;
                            st.connects += 1;
                        }
                        for f in &filters {
                            let _ = client.try_subscribe(f.clone(), rumqttc::QoS::AtMostOnce);
                        }
                    }
                    Ok(rumqttc::Event::Incoming(rumqttc::Packet::Publish(p))) => {
                        // TRAFFIC, counted for the loopback telemetry
                        // (ROAD-3478): the bus is the trunk's wire, and this is
                        // one message a remote frame sent (an ack batch, a
                        // reject, a voice chunk — whatever the link subscribed).
                        apk_plugin_runner::loopback::packet_received();
                        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                        st.received += 1;
                        st.inbox.push_back((p.topic.to_string(), String::from_utf8_lossy(&p.payload).into_owned()));
                        if st.inbox.len() > 50_000 {
                            st.inbox.pop_front();
                        }
                    }
                    Ok(_) => {}
                    Err(_) => {
                        state.lock().unwrap_or_else(|e| e.into_inner()).connected = false;
                        std::thread::sleep(Duration::from_secs(2));
                    }
                }
            }
        });
        link
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, LinkState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Publish at QoS 0, not retained. False when the broker is not connected.
    pub fn publish(&self, topic: &str, payload: &str) -> bool {
        if !self.lock().connected {
            return false;
        }
        let Some(c) = &self.client else { return false };
        // Counted (ROAD-3478): a refusal is a publish_failure, not silence.
        if !apk_plugin_runner::loopback::published(c.try_publish(topic, rumqttc::QoS::AtMostOnce, false, payload.as_bytes().to_vec()).is_ok()) {
            return false;
        }
        self.lock().published += 1;
        true
    }

    /// Take every message received so far.
    pub fn drain(&self) -> Vec<(String, String)> {
        self.lock().inbox.drain(..).collect()
    }

    pub fn stats(&self) -> LinkStats {
        let st = self.lock();
        LinkStats { broker: self.broker.clone(), connected: st.connected, published: st.published, received: st.received, connects: st.connects }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_twin_topics_are_the_contracts() {
        assert_eq!(line_topic("dante", "dante-01"), "APK.audio/System/Protocols/trunk_sim/dante/Frame/dante-01/line");
        assert_eq!(leaf_filter("ack"), "APK.audio/System/Protocols/trunk_sim/+/Frame/+/ack");
        assert_eq!(protocol_line_topic("dante"), "APK.audio/System/Protocols/trunk_sim/dante/Frames/line");
        assert_eq!(protocol_filter("ack"), "APK.audio/System/Protocols/trunk_sim/+/Frames/ack");
        assert_eq!(
            parse_topic("APK.audio/System/Protocols/trunk_sim/dante/Frame/dante-01/reject"),
            Some(("dante".into(), "dante-01".into(), "reject".into()))
        );
    }
}
