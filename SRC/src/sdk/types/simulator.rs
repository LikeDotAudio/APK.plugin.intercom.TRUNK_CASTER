//! TRUNK-SIMULATOR: the fader, productions, presets, blackouts, the day schedule and the timeline.
//!
//! Part of `sdk::types`, which re-exports every name here.

use super::*;

// ---------------------------------------------------------------------------
// TRUNK-SIMULATOR
// ---------------------------------------------------------------------------

/// The fader. Edit `fader.json` or POST `/api/fader`; the runtime re-reads
/// it every tick.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fader {
    /// Simulated seconds per wall-clock second. 0 pauses the clock.
    pub speed: f64,
    /// Synthetic requests per simulated minute.
    pub requests_per_minute: f64,
    /// Mean hold time of a synthetic connection, simulated seconds.
    pub mean_hold_seconds: f64,
    /// Every active connection cross-checks itself at this rate.
    pub crosscheck_every_seconds: f64,
    /// A timeline sample is taken at this rate (simulated seconds).
    pub sample_every_seconds: f64,
    /// Synthetic load on/off. Real requests are always served.
    pub running: bool,
    /// RNG seed for reproducible runs.
    pub seed: u64,
    /// The broadcast day: how the load moves through the news cycle.
    #[serde(default)]
    pub day: DaySchedule,
    /// Park and sweep: a finished call stays connected but muted until the
    /// next round-robin sweep, which runs this often (simulated seconds).
    /// Calling the same place again before the sweep unmutes instantly.
    #[serde(default = "default_round_robin")]
    pub round_robin_seconds: f64,
    /// The green lease on a line, simulated seconds (15 minutes). Using the
    /// line resets it; when it runs out the line shows red ("may be dead"),
    /// its bandwidth goes on hold and it is the first to be reclaimed.
    #[serde(default = "default_lease")]
    pub lease_seconds: f64,
    /// The event preset these settings came from; empty when set by hand.
    #[serde(default)]
    pub preset: String,
    /// Productions: a studio made available with a fixed number of trunks
    /// and a flood of callers aimed at it.
    #[serde(default)]
    pub productions: Vec<Production>,
    /// Bookings the simulated traffic places on the timeline per simulated
    /// hour: a port held for a program a little ahead of time.
    #[serde(default = "default_bookings_per_hour")]
    pub bookings_per_hour: f64,
    /// Calls inside the building: per simulated hour, every site with more
    /// than one frame calls between its own frames this often. Flat, not
    /// shaped by the news cycle.
    #[serde(default = "default_in_building")]
    pub in_building_calls_per_hour: f64,
}

/// A production: one studio made available with `trunks` trunks and
/// `calls_per_minute` callers aimed at it from everywhere else while it is
/// on air. The studio's trunks are the bottleneck: once they are all busy
/// every further caller gets a busy signal (a denial), like a phone-in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Production {
    pub enabled: bool,
    pub name: String,
    /// Frame id of the studio (`london-01`). Empty: the runtime picks a
    /// capital frame when the production is applied.
    #[serde(default)]
    pub studio: String,
    /// Trunks (casters) made available to the production at the studio.
    pub trunks: usize,
    /// Callers per simulated minute while on air.
    pub calls_per_minute: f64,
    /// Mean time a caller stays on, simulated seconds.
    pub mean_hold_seconds: f64,
    /// On air from this hour to that hour, studio local time; -1 = all day.
    pub start_hour: f64,
    pub end_hour: f64,
    /// A segment that repeats inside that window: on air for `for_minutes`
    /// from `at_minute` of every `every_minutes` (a phone-in at :30 of every
    /// hour, between the news: 60, 30, 30). 0 = on air the whole window.
    #[serde(default)]
    pub every_minutes: f64,
    #[serde(default)]
    pub at_minute: f64,
    #[serde(default)]
    pub for_minutes: f64,
}

impl Production {
    /// Is the production on air at this local time of day (seconds)?
    pub fn on_air_at(&self, local_tod_secs: f64) -> bool {
        if !self.enabled {
            return false;
        }
        let tod = local_tod_secs.rem_euclid(86_400.0);
        if self.every_minutes > 0.0 && ((tod / 60.0 - self.at_minute).rem_euclid(self.every_minutes)) >= self.for_minutes {
            return false;
        }
        if self.start_hour < 0.0 || self.end_hour < 0.0 {
            return true;
        }
        let h = tod / 3600.0;
        if self.start_hour <= self.end_hour {
            h >= self.start_hour && h < self.end_hour
        } else {
            h >= self.start_hour || h < self.end_hour
        }
    }
}

/// One production's counters at a sample.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProductionSample {
    /// Callers that tried since the production was applied.
    pub offered: u64,
    pub answered: u64,
    /// Busy signals: every trunk at the studio was taken.
    pub busy: u64,
    /// Callers on the line right now.
    pub live: usize,
    /// Trunks in use at the studio right now, of `trunks` made available.
    pub trunks_used: usize,
    pub trunks: usize,
    pub on_air: bool,
    pub studio: String,
}

/// What a production achieved over a run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProductionSummary {
    pub studio: String,
    pub trunks: usize,
    pub offered: u64,
    pub answered: u64,
    pub busy: u64,
    pub peak_live: usize,
    /// Sim time of the first busy signal, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_busy_sim: Option<f64>,
}

/// An event preset: a complete fader for something worth watching, and the
/// one major event of its day. Pressing it puts the clock `lead_hours`
/// before that event, so the surge starts in front of you.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub blurb: String,
    pub fader: Fader,
    /// When the major event starts, hours: local time at the first
    /// production's studio (or the anchor zone when there is none), or UTC
    /// when `surge_utc`.
    pub surge_hour: f64,
    #[serde(default)]
    pub surge_utc: bool,
    /// How long before the event the clock starts, hours.
    pub lead_hours: f64,
}

impl Preset {
    /// The UTC hour to start the clock at, given the local offset (hours)
    /// of the place the event happens.
    pub fn start_utc_hour(&self, local_offset_hours: f64) -> f64 {
        let off = if self.surge_utc { 0.0 } else { local_offset_hours };
        (self.surge_hour - self.lead_hours - off).rem_euclid(24.0)
    }
}

/// The event presets, one major event per day each. `base` supplies what a
/// preset does not set: seed, round robin, lease, sampling.
pub fn presets(base: &Fader) -> Vec<Preset> {
    let day = |hourly: f64, radio: f64, casts: &[(f64, f64)], overnight: f64, blackout: bool| DaySchedule {
        enabled: true,
        start_hour: -1.0,
        hourly_news: hourly,
        radio_prep: radio,
        newscasts: casts.iter().map(|(h, p)| Newscast { hour: *h, peak: *p }).collect(),
        overnight,
        blackout: Blackout { enabled: blackout, ..base.day.blackout },
        // A preset is its own one major event: no Olympics on top.
        olympics: Olympics { enabled: false, ..base.day.olympics.clone() },
    };
    let prod = |name: &str, trunks: usize, cpm: f64, hold: f64, start: f64, end: f64| Production {
        enabled: true,
        name: name.into(),
        studio: String::new(),
        trunks,
        calls_per_minute: cpm,
        mean_hold_seconds: hold,
        start_hour: start,
        end_hour: end,
        every_minutes: 0.0,
        at_minute: 0.0,
        for_minutes: 0.0,
    };
    // (surge hour, lead hours, surge in UTC)
    type Surge = (f64, f64, bool);
    let f = |id: &str, name: &str, blurb: &str, speed: f64, rpm: f64, hold: f64, (surge_hour, lead_hours, surge_utc): Surge, day: DaySchedule, productions: Vec<Production>| Preset {
        id: id.into(),
        name: name.into(),
        blurb: blurb.into(),
        fader: Fader {
            speed,
            requests_per_minute: rpm,
            mean_hold_seconds: hold,
            crosscheck_every_seconds: base.crosscheck_every_seconds,
            sample_every_seconds: base.sample_every_seconds,
            running: true,
            seed: base.seed,
            day,
            round_robin_seconds: base.round_robin_seconds,
            lease_seconds: base.lease_seconds,
            preset: id.into(),
            productions,
            bookings_per_hour: base.bookings_per_hour,
            in_building_calls_per_hour: base.in_building_calls_per_hour,
        },
        surge_hour,
        surge_utc,
        lead_hours,
    };
    // A newscast builds for an hour: start an hour early to watch it climb.
    // A production switches on at its hour: start a quarter hour early.
    let local = |h: f64, lead: f64| (h, lead, false);
    // The routine day: hourly rushes and radio prep, no newscast.
    let routine = day(3.0, 2.0, &[], 0.3, true);
    vec![
        f("broadcast-day", "Broadcast day", "The news cycle as it is: hourly rushes, radio prep, quiet overnight, and the one big newscast at 18:00 local. Starts at 17:00.", 120.0, 6000.0, 120.0, local(18.0, 1.0), day(3.0, 2.0, &[(18.0, 6.0)], 0.3, true), vec![]),
        f("quiet-night", "Quiet night", "Overnight: a trickle of calls, long holds, nothing scheduled. Starts at 01:00 local. Watch parked lines and leases.", 60.0, 600.0, 400.0, local(1.0, 0.0), day(1.5, 1.2, &[], 0.3, true), vec![]),
        f("morning-drive", "Morning drive", "Every station on the air at once, short calls, the 06:00 newscast on top. Starts at 05:00 local.", 120.0, 7000.0, 90.0, local(6.0, 1.0), day(4.0, 3.0, &[(6.0, 6.0)], 0.3, true), vec![]),
        f("breaking-news", "Breaking news", "The story breaks at 16:00 local: hourly rushes at ×8, the newscast at ×10, callers everywhere. Starts at 15:00.", 120.0, 9000.0, 100.0, local(16.0, 1.0), day(8.0, 3.0, &[(16.0, 10.0)], 0.6, true), vec![]),
        f("phone-in", "Phone-in show", "One studio, 8 trunks made available, 2000 callers a minute from 09:00 to 12:00 local. Starts at 08:45. Most of them hear busy.", 120.0, 3000.0, 120.0, local(9.0, 0.25), routine.clone(), vec![prod("Phone-in", 8, 2000.0, 90.0, 9.0, 12.0)]),
        f("election-night", "Election night", "The results desk: 8 trunks, 3000 callers a minute from 18:00 local until 02:00, the 18:00 results newscast at ×8. Starts at 17:00.", 120.0, 6000.0, 150.0, local(18.0, 1.0), day(6.0, 2.0, &[(18.0, 8.0)], 0.8, true), vec![prod("Results desk", 8, 3000.0, 150.0, 18.0, 2.0)]),
        f("telethon", "Telethon", "Two studios, 8 trunks each, 4000 callers a minute into each from 09:00 to 21:00 local. Starts at 08:45. The trunks are the bottleneck.", 120.0, 3000.0, 120.0, local(9.0, 0.25), routine.clone(), vec![prod("Telethon A", 8, 4000.0, 180.0, 9.0, 21.0), prod("Telethon B", 8, 4000.0, 180.0, 9.0, 21.0)]),
        f("world-cup-final", "World Cup final", "Three studios on three continents, 8 trunks each, 5000 callers a minute into each for the two hours of the match, 15:00 to 17:00 local, the final whistle newscast at ×10. Starts at 14:45.", 120.0, 8000.0, 120.0, local(15.0, 0.25), day(5.0, 2.0, &[(17.0, 10.0)], 0.6, true), vec![prod("Stadium desk", 8, 5000.0, 120.0, 15.0, 17.0), prod("Studio two", 8, 5000.0, 120.0, 15.0, 17.0), prod("Studio three", 8, 5000.0, 120.0, 15.0, 17.0)]),
        f("daily-reset", "Daily reset drill", "Starts at 10:55 UTC: five minutes later everything disconnects, at 12:00 it all comes back. Watch the reconnect wave.", 60.0, 6000.0, 120.0, (11.0, 5.0 / 60.0, true), routine.clone(), vec![]),
        f("flat-load", "Flat load", "No news cycle: a steady 3000 requests a minute from 12:00 local. The control group.", 120.0, 3000.0, 120.0, local(12.0, 0.0), DaySchedule { enabled: false, ..routine.clone() }, vec![]),
        f("stress", "Stress test", "20000 requests a minute, one-minute holds, four times faster, from 12:00 local. Find the ceiling.", 240.0, 20000.0, 60.0, local(12.0, 0.0), DaySchedule { enabled: false, ..routine.clone() }, vec![]),
    ]
}

fn default_round_robin() -> f64 {
    60.0
}

fn default_bookings_per_hour() -> f64 {
    12.0
}

fn default_lease() -> f64 {
    900.0
}

fn default_in_building() -> f64 {
    100.0
}

impl Default for Fader {
    fn default() -> Self {
        Fader {
            speed: 1.0,
            requests_per_minute: 30.0,
            // An average call lasts ten minutes.
            mean_hold_seconds: 600.0,
            crosscheck_every_seconds: 5.0,
            sample_every_seconds: 5.0,
            running: true,
            seed: 7,
            day: DaySchedule::default(),
            round_robin_seconds: default_round_robin(),
            lease_seconds: default_lease(),
            preset: String::new(),
            productions: Vec::new(),
            bookings_per_hour: default_bookings_per_hour(),
            in_building_calls_per_hour: default_in_building(),
        }
    }
}

/// The daily reset: at `start_hour` (UTC on the simulated clock) everything
/// disconnects and every sender is reset; at `end_hour` traffic reconnects.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Blackout {
    pub enabled: bool,
    pub start_hour: f64,
    pub end_hour: f64,
}

impl Default for Blackout {
    fn default() -> Self {
        Blackout { enabled: true, start_hour: 11.0, end_hour: 12.0 }
    }
}

impl Blackout {
    pub fn active_at(&self, utc_tod_secs: f64) -> bool {
        if !self.enabled {
            return false;
        }
        let h = utc_tod_secs.rem_euclid(86_400.0) / 3600.0;
        if self.start_hour <= self.end_hour {
            h >= self.start_hour && h < self.end_hour
        } else {
            h >= self.start_hour || h < self.end_hour
        }
    }
}

/// A newscast surge: builds for an hour, peaks the last quarter before and
/// the first half hour after `hour`, fades by one hour after.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Newscast {
    /// Local hour, 0..24 (18.0 = 6pm).
    pub hour: f64,
    /// Peak multiplier.
    pub peak: f64,
}

/// The news cycle. `requests_per_minute` is the quiet baseline; these
/// multipliers shape it through the day. Every site follows its own local
/// time (solar time from its longitude), so the surges sweep around the
/// globe with the sun: usage per region.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaySchedule {
    pub enabled: bool,
    /// Simulated UTC time of day at sim_time 0, in hours (e.g. 6.0 = 06:00).
    /// Negative means "the wall clock's time of day when the runtime booted".
    pub start_hour: f64,
    /// Hourly news rush, :55 to :10, peaking on the hour.
    pub hourly_news: f64,
    /// Radio prep on the hours and halves, :25 to :35 and :55 to :05.
    pub radio_prep: f64,
    /// The newscasts: 06:00, 12:00 and the big one at 18:00 by default.
    #[serde(default = "default_newscasts")]
    pub newscasts: Vec<Newscast>,
    /// Overnight (00:00 to 05:00) multiplier.
    pub overnight: f64,
    /// Daily disconnect-all at 11:00 UTC, reconnect at 12:00.
    #[serde(default)]
    pub blackout: Blackout,
    /// The Olympics, once a day at one UTC moment for the whole globe.
    #[serde(default)]
    pub olympics: Olympics,
}

/// The Olympics: once a day at `hour` UTC for `hours` hours. Television
/// and radio follow the sun, site by site; the Games happen at one moment,
/// so every site surges at once. The venue studio (`venue`, a frame id;
/// empty: the runtime picks a capital) takes callers from everywhere like a
/// production.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Olympics {
    pub enabled: bool,
    /// UTC hour the event goes on air, 0..24.
    pub hour: f64,
    /// How long it is on air, hours.
    pub hours: f64,
    /// Load multiplier at every site while it is on air.
    pub peak: f64,
    #[serde(default)]
    pub venue: String,
    pub trunks: usize,
    /// Callers per simulated minute into the venue while on air.
    pub calls_per_minute: f64,
    pub mean_hold_seconds: f64,
}

impl Default for Olympics {
    fn default() -> Self {
        Olympics { enabled: true, hour: 19.0, hours: 2.0, peak: 5.0, venue: String::new(), trunks: 8, calls_per_minute: 3000.0, mean_hold_seconds: 120.0 }
    }
}

impl Olympics {
    /// Hours since the event went on air at this UTC time of day, if within
    /// the day's window (half an hour of build-up before, half after).
    fn since(&self, utc_tod_secs: f64) -> f64 {
        let x = (utc_tod_secs / 3600.0 - self.hour).rem_euclid(24.0);
        if x > 12.0 {
            x - 24.0
        } else {
            x
        }
    }

    /// Is the event on air at this UTC time of day?
    pub fn on_air_at(&self, utc_tod_secs: f64) -> bool {
        let x = self.since(utc_tod_secs);
        self.enabled && x >= 0.0 && x < self.hours
    }

    /// The global surge at this UTC time of day: builds for half an hour,
    /// holds `peak` while on air, fades over half an hour.
    pub fn multiplier(&self, utc_tod_secs: f64) -> f64 {
        if !self.enabled {
            return 1.0;
        }
        let x = self.since(utc_tod_secs);
        if x < -0.5 || x > self.hours + 0.5 {
            1.0
        } else if x < 0.0 {
            1.0 + (self.peak - 1.0) * ((x + 0.5) / 0.5)
        } else if x <= self.hours {
            self.peak
        } else {
            1.0 + (self.peak - 1.0) * (1.0 - (x - self.hours) / 0.5)
        }
    }
}

fn default_newscasts() -> Vec<Newscast> {
    vec![Newscast { hour: 6.0, peak: 4.0 }, Newscast { hour: 12.0, peak: 4.0 }, Newscast { hour: 18.0, peak: 6.0 }]
}

impl Default for DaySchedule {
    fn default() -> Self {
        DaySchedule { enabled: true, start_hour: -1.0, hourly_news: 3.0, radio_prep: 2.0, newscasts: default_newscasts(), overnight: 0.3, blackout: Blackout::default(), olympics: Olympics::default() }
    }
}

impl DaySchedule {
    /// Load multiplier at a local time of day (seconds since midnight).
    pub fn multiplier(&self, tod_secs: f64) -> f64 {
        if !self.enabled {
            return 1.0;
        }
        let tod = tod_secs.rem_euclid(86_400.0);
        let hour = tod / 3600.0;
        let minute = (tod % 3600.0) / 60.0;
        let mut m = 1.0_f64;

        // Overnight quiet.
        if hour < 5.0 {
            m *= self.overnight;
        }
        // Hourly news rush: triangle from :55 up to :00 and down to :10.
        let dist_to_hour = minute.min(60.0 - minute);
        if minute >= 55.0 {
            m = m.max(1.0 + (self.hourly_news - 1.0) * ((minute - 55.0) / 5.0));
        } else if minute <= 10.0 {
            m = m.max(1.0 + (self.hourly_news - 1.0) * (1.0 - minute / 10.0));
        }
        // Radio prep: bumps around :00 and :30.
        let dist_to_half = (minute - 30.0).abs();
        for d in [dist_to_hour, dist_to_half] {
            if d <= 5.0 {
                m = m.max(1.0 + (self.radio_prep - 1.0) * (1.0 - d / 5.0));
            }
        }
        // Newscasts.
        for n in &self.newscasts {
            let mut x = hour - n.hour;
            if x > 12.0 {
                x -= 24.0;
            } else if x < -12.0 {
                x += 24.0;
            }
            let v = if !(-1.0..=1.0).contains(&x) {
                1.0
            } else if x < -0.25 {
                1.0 + (n.peak - 1.0) * ((x + 1.0) / 0.75)
            } else if x <= 0.5 {
                n.peak
            } else {
                1.0 + (n.peak - 1.0) * (1.0 - (x - 0.5) / 0.5)
            };
            m = m.max(v);
        }
        m
    }

    /// Local time of day at a longitude for a UTC time of day: solar time,
    /// one hour per 15 degrees, no daylight saving.
    pub fn local_tod(utc_tod_secs: f64, lon: f64) -> f64 {
        (utc_tod_secs + lon / 15.0 * 3600.0).rem_euclid(86_400.0)
    }

    /// Multiplier for a site at `lon` when UTC time of day is `utc_tod_secs`.
    /// Television and radio by the site's own clock, the Olympics by UTC.
    pub fn multiplier_at(&self, utc_tod_secs: f64, lon: f64) -> f64 {
        let m = self.multiplier(Self::local_tod(utc_tod_secs, lon));
        if self.enabled {
            m.max(self.olympics.multiplier(utc_tod_secs))
        } else {
            m
        }
    }

    pub fn biggest_peak(&self) -> f64 {
        self.newscasts.iter().map(|n| n.peak).fold(1.0, f64::max).max(self.hourly_news).max(self.radio_prep).max(if self.olympics.enabled { self.olympics.peak } else { 1.0 })
    }
}

/// One point on the usage graph.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Sample {
    pub sim_time: f64,
    pub wall_time: String,
    pub active: usize,
    pub active_via: usize,
    pub trunks: usize,
    pub granted_total: u64,
    pub granted_via_total: u64,
    pub denied_total: u64,
    pub released_total: u64,
    pub channel_utilization: f64,
    pub caster_utilization: f64,
    pub crosschecks_ok: u64,
    pub crosschecks_failed: u64,
    /// Simulated time of day, seconds since midnight.
    #[serde(default)]
    pub time_of_day: f64,
    /// Load multiplier from the day schedule at this sample.
    #[serde(default = "one")]
    pub load_multiplier: f64,
    /// Lines parked (connected but muted) at this sample.
    #[serde(default)]
    pub muted: usize,
    #[serde(default)]
    pub blackout: bool,
    /// Live calls touching each continent at this sample.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub continents: std::collections::BTreeMap<String, usize>,
    /// Every production's counters at this sample, by production name.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub productions: std::collections::BTreeMap<String, ProductionSample>,
}

pub(super) fn one() -> f64 {
    1.0
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Timeline {
    pub wire_version: u32,
    pub samples: Vec<Sample>,
}
