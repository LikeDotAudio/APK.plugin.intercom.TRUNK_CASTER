use super::*;

#[test]
fn repeating_segment_is_on_air_at_the_half_hours_only() {
    let p: Production = serde_json::from_str(r#"{"enabled":true,"name":"Phone-in","trunks":8,"calls_per_minute":20,"mean_hold_seconds":180,"start_hour":6,"end_hour":24,"every_minutes":60,"at_minute":30,"for_minutes":30}"#).unwrap();
    let at = |h: f64, m: f64| (h * 60.0 + m) * 60.0;
    assert!(p.on_air_at(at(9.0, 30.0)) && p.on_air_at(at(9.0, 59.0)));
    assert!(!p.on_air_at(at(9.0, 0.0)) && !p.on_air_at(at(9.0, 29.0)));
    assert!(!p.on_air_at(at(5.0, 45.0)), "outside the 06-24 window");
    // Old fader files have no segment fields: on air the whole window.
    let old: Production = serde_json::from_str(r#"{"enabled":true,"name":"x","trunks":1,"calls_per_minute":1,"mean_hold_seconds":1,"start_hour":6,"end_hour":24}"#).unwrap();
    assert!(old.on_air_at(at(9.0, 0.0)));
}

#[test]
fn presets_start_before_their_one_event() {
    let all = presets(&Fader::default());
    // Saskatchewan (UTC-6): the 18:00 newscast, an hour early, is 23:00 UTC.
    let day = all.iter().find(|p| p.id == "broadcast-day").unwrap();
    assert_eq!(day.start_utc_hour(-6.0), 23.0);
    // The reset drill is in UTC wherever you are.
    let reset = all.iter().find(|p| p.id == "daily-reset").unwrap();
    assert!((reset.start_utc_hour(9.0) - (11.0 - 5.0 / 60.0)).abs() < 1e-9);
    for p in &all {
        assert!(p.fader.day.newscasts.len() <= 1 && !p.fader.day.olympics.enabled, "{} has more than one major event", p.id);
    }
}

#[test]
fn olympics_surge_everywhere_at_once() {
    let d = DaySchedule::default();
    let at = |h: f64| h * 3600.0;
    // 19:00 UTC for two hours: Tokyo and Lima surge together.
    for lon in [139.7, -77.0] {
        assert_eq!(d.multiplier_at(at(20.0), lon).max(d.olympics.peak), d.multiplier_at(at(20.0), lon));
    }
    assert!(d.olympics.on_air_at(at(19.0)) && !d.olympics.on_air_at(at(21.0)));
    // Half an hour of build-up, nothing the rest of the day.
    assert!((d.olympics.multiplier(at(18.75)) - 3.0).abs() < 1e-9);
    assert_eq!(d.olympics.multiplier(at(7.0)), 1.0);
    // Older fader files pick up the defaults.
    let f: Fader = serde_json::from_str(&serde_json::to_string(&Fader::default()).unwrap().replace(",\"in_building_calls_per_hour\":100.0", "")).unwrap();
    assert_eq!(f.in_building_calls_per_hour, 100.0);
}
