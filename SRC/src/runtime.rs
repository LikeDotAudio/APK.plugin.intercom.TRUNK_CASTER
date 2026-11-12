//! The runtime: owns the repertoire, the routing state, the crosspoint log,
//! the simulator clock and the folder contract. `tick()` is the heartbeat.

use crate::crosspoints::{user_port, CrosspointLog};
use crate::discover::{self, Repertoire};
use crate::frame;
use crate::routing::{CrossCheck, RouteAsk, State};
use crate::snmp;
use crate::users;
use crate::util::{self, Rng};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use crate::sdk::folders::Layout;
use crate::sdk::*;

// `impl Runtime` is spread over `runtime/`, one file per part.
mod boot;
mod heartbeat;
mod interface;
mod renames;
mod volume;
mod gpio;
mod capture;
mod simulator;
mod bookings;
mod persistence;

const RECENT_RECORDS: usize = 300;
const MAX_SAMPLES: usize = 3000;
const SIM_RECORDS_ON_DISK: usize = 300;
const PERSIST_EVERY: Duration = Duration::from_millis(1000);
/// The Olympics venue's name in the production counters.
const OLYMPICS: &str = "Olympics";

pub struct Runtime {
    pub layout: Layout,
    pub shape: Shape,
    pub site: String,
    pub endpoint: String,
    pub repertoire: Repertoire,
    pub relay: RelayConfig,
    pub sites: Sites,
    pub globe: GlobeConfig,
    pub recent_prefs: VecDeque<Preference>,
    pref_seq: u64,
    pub state: State,
    pub recent_labels: VecDeque<LabelEvent>,
    pub recent_relay_events: VecDeque<RelayEvent>,
    pub recent_gains: VecDeque<GainEvent>,
    /// The frames' voices, re-assembled from the wave sender's two cuts.
    pub voices: crate::voices::SharedVoices,
    label_seq: u64,
    relay_seq: u64,
    gain_seq: u64,
    pub crosspoints: CrosspointLog,
    pub policy: VendorPolicy,
    pub fader: Fader,
    pub sim_time: f64,
    pub timeline: Timeline,
    pub last_crosscheck: CrossCheck,
    pub crosschecks_ok: u64,
    pub crosschecks_failed: u64,
    pub started_at: String,
    pub bad_requests: Vec<(PathBuf, String)>,
    pub offers: Vec<PanelOffer>,
    pub recent_records: VecDeque<UserRecord>,
    pub recent_gpio: VecDeque<GpioEvent>,
    pub recent_renames: VecDeque<RenameDispatch>,
    pub log: VecDeque<String>,
    /// The Ward-Beck TCP port: remote frames (simulator containers, real
    /// frames) connect here and speak crosspoint lines.
    pub hub: crate::wb::Hub,
    pub remotes: crate::wb::Remotes,
    pub wb_endpoint: Option<String>,
    mismatch_streak: HashMap<String, u32>,
    /// Simulated time of day at sim_time 0, seconds since midnight.
    day_start_secs: f64,
    /// Files to write, flushed by the caller *after* the runtime lock is
    /// released so slow disks (Docker mounts, OneDrive) never starve the
    /// HTTP and Ward-Beck threads.
    pending_writes: Vec<(PathBuf, String)>,
    /// Files to delete, same treatment.
    pending_deletes: Vec<PathBuf>,
    /// Boot time, so simulator record ids are unique across runs.
    boot_unix: u64,
    /// The daily disconnect window is in force.
    pub blackout_active: bool,
    /// Next round-robin sweep of parked lines (simulated time).
    next_sweep: f64,
    last_sweep: f64,
    /// The simulation recorder: one run per set of parameters.
    pub recorder: crate::recorder::Recorder,
    /// Every trunk's use count by simulated day and hour, and the days it
    /// was locked for an hour or more: the globe's colours and trend view.
    pub trends: crate::trends::Trends,
    /// Lights asked to blink by a GPIO "blink panel", until when.
    pub blinks: HashMap<String, Instant>,
    /// A capture in progress (START pressed, STOP not yet).
    pub capture: Option<Capture>,
    /// Telemetry stream to the pages.
    /// `simulate`: no folders or pages are written while ticking.
    pub headless: bool,
    last_pages: Instant,
    rng: Rng,
    next_arrival: f64,
    next_crosscheck: f64,
    next_sample: f64,
    sim_counter: u64,
    req_counter: u64,
    gpio_seq: u64,
    rename_seq: u64,
    dirty: bool,
    last_persist: Instant,
    advertised: HashMap<String, String>,
    sim_on_disk: VecDeque<String>,
    /// Every production's running counters, by production name.
    pub production_stats: BTreeMap<String, ProductionSample>,
    /// Next caller for each production (simulated time), by index.
    next_production_arrival: Vec<f64>,
    /// Next call inside a building (simulated time).
    next_building_arrival: f64,
    /// Next caller into the Olympics venue (simulated time).
    next_olympics_arrival: f64,
    /// The booking timeline: ports held for programs.
    pub bookings: crate::bookings::Bookings,
    /// When the simulated traffic next places a booking (simulated time).
    next_sim_booking: f64,
}

fn kind_str_pub(k: RouteKind) -> &'static str {
    match k {
        RouteKind::Direct => "direct",
        RouteKind::Via => "via",
    }
}

const SIM_NAMES: &[&str] = &[
    "Andrey", "Sam", "Priya", "Jonas", "Mei", "Tariq", "Lena", "Diego", "Ama", "Noor", "Kofi", "Yuki", "Ivan", "Zoe", "Omar", "Hana",
];

const SIM_REASONS: &[&str] = &[
    "director to floor", "camera check", "truck to control room", "comms test", "stage manager call", "IFB to talent",
    "engineering tie-line", "producer to graphics", "replay cue", "audio to video",
];

/// A connection reply (the Trunk-Caster SDK's `client::reply`).
fn reply(id: &str, status: ReplyStatus, connection: Option<Connection>, reason: Option<String>, now: String) -> Reply {
    Reply { wire_version: WIRE_VERSION, id: id.into(), status, connection, reason, replied_at: now }
}
