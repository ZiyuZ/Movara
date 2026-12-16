use movara_core::{
    road_network::{SignCalendar, SignWindow},
    *,
};
use movara_scene::RoadProject;

fn map(rule: &str, extra: &str) -> String {
    let segment = |s, links: &str| {
        format!(
            r#"<laneSection s="{s}"><center><lane id="0" type="none"/></center><right><lane id="-1" type="driving"><link>{links}</link><width sOffset="0" a="3.5" b="0" c="0" d="0"/><speed sOffset="0" max="54" unit="km/h"/></lane></right></laneSection>"#
        )
    };
    let start = segment(0, r#"<successor id="-1"/>"#);
    let end = segment(150, r#"<predecessor id="-1"/>"#);
    format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="9"/><road id="r" length="300" junction="-1">
    <planView><geometry s="0" x="0" y="0" hdg="0" length="300"><line/></geometry></planView>
    <lanes>{start}{end}</lanes>
    <signals><signal id="A" type="custom" subtype="-1" s="5" t="-4" zOffset="2" orientation="+" dynamic="no"><semantics>{rule}</semantics></signal>{extra}</signals></road></OpenDRIVE>"#
    )
}
const RAIN: &str =
    r#"<speed type="maximum" value="18" unit="km/h"/><supplementaryEnvironment type="rain"/>"#;
fn world(
    xml: String,
    preset: TrafficModelPreset,
    count: usize,
) -> Result<OpenWorldTraffic, CoreError> {
    let p = RoadProject::from_xodr("Rules", xml)?;
    let back = RoadProject::from_xodr("Back", p.export_xodr()?.xml)?;
    OpenWorldTraffic::new(
        back.compile()?.unwrap(),
        TrafficFlowConfig {
            target_vehicle_count: count,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(0),
            heterogeneity: 0.,
            cruise_speed_mps: 15.,
            traffic_model: preset,
            ..Default::default()
        },
        37,
    )
}

#[test]
fn speed_and_end_apply_to_vehicle_classes_and_propagate_through_sections() -> Result<(), CoreError>
{
    let rule=RAIN.replace("<supplementaryEnvironment",r#"<supplementaryProhibits><vehicle><type>car</type></vehicle></supplementaryProhibits><supplementaryEnvironment"#);
    let end = r#"<signal id="B" s="200" t="-3" orientation="+" dynamic="no" type="custom" subtype="-1" zOffset="2"><semantics><speed type="maximumEnd"/></semantics></signal>"#;
    let mut w = world(map(&rule, end), TrafficModelPreset::MovaraNative, 0)?;
    assert_eq!(w.posted_speed_limit(0, 20., false)?, 15.);
    w.set_environment(EnvironmentState::rain())?;
    assert_eq!(w.posted_speed_limit(0, 4., false)?, 15.);
    assert_eq!(w.posted_speed_limit(0, 20., false)?, 5.);
    assert_eq!(w.posted_speed_limit(1, 10., false)?, 5.);
    assert_eq!(w.posted_speed_limit(1, 10., true)?, 15.);
    assert_eq!(w.posted_speed_limit(1, 60., false)?, 15.);
    w.set_environment(EnvironmentState::clear())?;
    assert_eq!(w.posted_speed_limit(1, 10., false)?, 15.);
    Ok(())
}

#[test]
fn weekly_clock_crosses_midnight_and_validates_schedule_atomically() -> Result<(), CoreError> {
    let rule = r#"<priority type="stop"/><supplementaryTime type="time" value="1"/><supplementaryAllows><vehicle><type>bicycle</type></vehicle></supplementaryAllows>"#;
    let mut w = world(map(rule, ""), TrafficModelPreset::IdmStandard, 0)?;
    assert_eq!(w.active_sign("A", false)?, None);
    let mut calendar = SignCalendar {
        week_start_s: 604799.5,
        ..Default::default()
    };
    calendar.windows.insert(
        "A".into(),
        vec![SignWindow {
            days: vec![7],
            start_s: 82000,
            end_s: 1,
        }],
    );
    w.set_sign_calendar(calendar.clone())?;
    assert_eq!(w.active_sign("A", false)?, Some(TrafficSign::Stop));
    assert_eq!(w.active_sign("A", true)?, None);
    let mut bad = calendar.clone();
    bad.windows.get_mut("A").unwrap()[0].days.push(8);
    assert!(w.set_sign_calendar(bad).is_err());
    assert_eq!(w.sign_calendar(), &calendar);
    for _ in 0..10 {
        w.step(0.1)?;
    }
    assert_eq!(w.active_sign("A", false)?, Some(TrafficSign::Stop));
    for _ in 0..6 {
        w.step(0.1)?;
    }
    assert_eq!(w.active_sign("A", false)?, None);
    Ok(())
}

#[test]
fn precipitation_and_visibility_are_distinct() -> Result<(), CoreError> {
    let mut w = world(
        map(&RAIN.replace("rain", "fog"), ""),
        TrafficModelPreset::IdmStandard,
        0,
    )?;
    w.set_environment(EnvironmentState::rain())?;
    assert_eq!(w.active_sign("A", false)?, None);
    w.set_environment(EnvironmentState::fog())?;
    assert_eq!(w.posted_speed_limit(1, 5., true)?, 5.);
    w.set_sign_calendar(SignCalendar {
        fog_below_m: 40.,
        ..Default::default()
    })?;
    assert_eq!(w.posted_speed_limit(1, 5., true)?, 15.);
    Ok(())
}

#[test]
fn weather_event_changes_driver_target_and_clear_restores_it_in_both_models()
-> Result<(), CoreError> {
    for preset in [
        TrafficModelPreset::MovaraNative,
        TrafficModelPreset::CarlaTm,
    ] {
        let mut w = world(map(RAIN, ""), preset, 1)?;
        w.submit_scenario_command(Command::RegisterScenarioEvents {
            events: vec![ScenarioEvent {
                id: "rain".into(),
                trigger: Trigger::AtTime { time_s: 0.1 },
                edge: TriggerEdge::Rising,
                max_fires: Some(1),
                cooldown_s: 0.,
                target: TargetSelector {
                    role: TargetRole::WorldLocation,
                    filter: TargetFilter::default(),
                    resolution: TargetResolution::ExistingOnly,
                },
                action: EventAction::WeatherTransition {
                    target: EnvironmentState::rain(),
                    transition_s: 1.,
                    surface_patch: None,
                },
            }],
        })?;
        let initial = w.vehicles()[0].id;
        for _ in 0..60 {
            w.step(0.05)?;
        }
        assert_eq!(w.posted_speed_limit(1, 5., false)?, 5.);
        assert_eq!(w.vehicles()[0].id, initial);
        assert!(
            w.vehicles()[0].speed <= 5.01,
            "{preset:?} {}",
            w.vehicles()[0].speed
        );
        w.set_environment(EnvironmentState::clear())?;
        assert_eq!(w.posted_speed_limit(1, 5., false)?, 15.);
        for _ in 0..50 {
            w.step(0.05)?;
        }
        assert!(
            w.vehicles()[0].speed > 5.05,
            "{preset:?} {}",
            w.vehicles()[0].speed
        );
    }
    Ok(())
}

#[test]
fn school_street_roundtrip_keeps_rules_on_opposite_approaches() -> Result<(), CoreError> {
    let mut w = world(
        include_str!("../../../assets/maps/SchoolStreet.xodr").into(),
        TrafficModelPreset::IdmStandard,
        0,
    )?;
    let walk = &w.network().crosswalks[0];
    assert!(walk.centerline.len() > 2);
    let mut calendar = SignCalendar {
        week_start_s: 8. * 3600.,
        ..Default::default()
    };
    calendar.windows.insert(
        "101".into(),
        vec![SignWindow {
            days: vec![],
            start_s: 7 * 3600,
            end_s: 9 * 3600,
        }],
    );
    w.set_sign_calendar(calendar)?;
    let lane = |id| {
        w.network()
            .driving_lanes
            .iter()
            .find(|l| l.key.lane_id == id)
            .unwrap()
            .index
    };
    let (school, wet) = (lane(-1), lane(1));
    let limit =
        |w: &OpenWorldTraffic, idx, bike| w.posted_speed_limit(idx, 40., bike).unwrap() * 3.6;
    assert!((limit(&w, school, false) - 30.).abs() < 1e-6);
    assert!((limit(&w, school, true) - 50.).abs() < 1e-6);
    assert!((limit(&w, wet, false) - 50.).abs() < 1e-6);
    w.set_environment(EnvironmentState::rain())?;
    assert!((limit(&w, school, false) - 30.).abs() < 1e-6);
    assert!((limit(&w, wet, false) - 25.).abs() < 1e-6);
    assert!((limit(&w, wet, true) - 25.).abs() < 1e-6);
    Ok(())
}
