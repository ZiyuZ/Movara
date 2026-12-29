//! End-to-end controller tests. Guardrail gaps are the same strips as the renderer.
use movara_core::{
    ControlMode, EgoControl, EntityId, GuardrailKind, GuardrailRun, LaneKey, RoadNetwork,
    StaticKind, StaticObject, Vec3, VehicleModel, World, WorldConfig, parse_xodr,
    simulation::population::{Location, PlacedVehicle, Population},
};

fn road() -> RoadNetwork {
    let source = parse_xodr(include_str!("data/plaza_crossing.xodr")).unwrap();
    RoadNetwork::from_xodr(&source, 1.).unwrap()
}

fn spawn(net: RoadNetwork, speed: f64) -> World {
    let population = Population {
        vehicles: vec![PlacedVehicle {
            name: "manual".into(),
            start: Location {
                key: LaneKey {
                    road_id: "1".into(),
                    section_index: 0,
                    lane_id: -1,
                    opposite: false,
                },
                x: 14.,
                y: -1.75,
            },
            model: Some(VehicleModel::ModelY),
            headsign: None,
            exit: None,
            stops: None,
            speed_mps: speed,
            curb_stop: None,
        }],
        ..Default::default()
    };
    World::new_with_population(
        net,
        WorldConfig {
            target_vehicle_count: 0,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(0),
            ..Default::default()
        },
        11,
        vec![],
        &population,
        (vec![], 20),
    )
    .unwrap()
}

fn start(net: RoadNetwork, speed: f64) -> World {
    let mut w = spawn(net, speed);
    w.set_ego_control_mode(EntityId(1), ControlMode::ExternalControl)
        .unwrap();
    w
}

fn rail(net: &mut RoadNetwork, a: f64, b: f64, z: f64) {
    net.view.guardrails.push(GuardrailRun {
        kind: GuardrailKind::Bike,
        dimensions: None,
        points: vec![Vec3::new(24., a, z), Vec3::new(24., b, z)],
    });
}

fn advance(w: &mut World, dt: f64, seconds: f64) {
    for _ in 0..(seconds / dt).round() as usize {
        w.step(dt).unwrap();
    }
}

#[test]
fn continuous_concrete_barriers_keep_their_profile_and_openings_from_opendrive() {
    let xml = include_str!("data/plaza_crossing.xodr").replace(
        "</objects>",
        r#"<object id="parapet" type="barrier" subtype="concreteBarrier" s="20" t="-1.75"
           zOffset="0" hdg="0" length="15" width="0.4" height="0.88">
        <repeat s="20" length="5" distance="0" tStart="-1.75" tEnd="-1.75" heightStart="0.88" heightEnd="1.1"
          widthStart="0.40" widthEnd="0.24" zOffsetStart="0" zOffsetEnd="0"/>
        <repeat s="30" length="5" distance="0" tStart="-1.75" tEnd="-1.75" heightStart="1.1" heightEnd="1.1"
          widthStart="0.24" widthEnd="0.24" zOffsetStart="0" zOffsetEnd="0"/>
        </object></objects>"#,
    );
    let net = RoadNetwork::from_xodr(&parse_xodr(&xml).unwrap(), 1.).unwrap();
    let rails = &net.view.guardrails;
    assert_eq!(rails.len(), 2);
    assert_eq!(rails[0].kind, GuardrailKind::Concrete);
    assert_eq!(rails[0].points.last().unwrap().x, 25.);
    assert_eq!(rails[1].points[0].x, 30.);
    let dimensions = rails[0].dimensions.as_ref().unwrap();
    assert_eq!(dimensions.len(), rails[0].points.len());
    assert!((dimensions[2][0] - 0.336).abs() < 1e-8);
    assert!((dimensions[2][1] - 0.968).abs() < 1e-8);
    let mut w = start(net, 12.);
    advance(&mut w, 0.05, 1.);
    assert_eq!(w.static_contact().unwrap().kind, StaticKind::Guardrail);
}

#[test]
fn thin_guardrail_blocks_a_fast_car_but_allows_backing_out() {
    for dt in [0.02, 0.05, 0.1] {
        let mut net = road();
        rail(&mut net, -5., 5., 0.);
        let mut w = start(net, 17.);
        let mut control = EgoControl {
            throttle: 1.,
            ..Default::default()
        };
        w.set_ego_control(control).unwrap();
        advance(&mut w, dt, 1.);
        let contact = w.static_contact().unwrap();
        assert_eq!(contact.kind, StaticKind::Guardrail);
        let car = &w.vehicles()[0];
        let end = car.pose.position.x + VehicleModel::ModelY.dimensions().0 / 2.;
        assert!((23.90..23.95).contains(&end), "{end}");
        assert!(contact.speed_mps > 16. && contact.time_s < 0.5);
        assert_eq!(car.speed, 0.);
        let held = car.pose;
        advance(&mut w, dt, 0.8);
        assert_eq!(w.vehicles()[0].pose, held);
        assert_eq!(w.static_contact(), Some(contact));
        control.reverse = true;
        w.set_ego_control(control).unwrap();
        advance(&mut w, dt, 1.);
        assert!(w.static_contact().is_none());
        assert!(w.vehicles()[0].pose.position.x < held.position.x - 0.8);
        assert!(w.impacts().is_empty());
    }
}

#[test]
fn opening_and_upper_deck_do_not_block_the_lane() {
    let mut net = road();
    rail(&mut net, -5., -3.1, 0.);
    rail(&mut net, -0.4, 5., 0.);
    rail(&mut net, -5., 5., 6.5);
    rail(&mut net, -5., 5., -5.);
    let mut w = start(net, 14.);
    advance(&mut w, 0.05, 1.2);
    assert!(w.static_contact().is_none());
    assert!(w.vehicles()[0].pose.position.x > 29.);
}

#[test]
fn a_post_clips_the_front_corner_even_when_the_centre_line_is_clear() {
    let mut net = road();
    net.static_objects.push(StaticObject {
        kind: StaticKind::Pier,
        start: [24., -0.65, 0.],
        end: None,
        width: 0.6,
        height: 6.2,
    });
    let mut w = start(net, 12.);
    advance(&mut w, 0.05, 1.2);
    let contact = w.static_contact().unwrap();
    assert_eq!(contact.kind, StaticKind::Pier);
    assert!(contact.position.y < -0.65);
    assert!(w.vehicles()[0].pose.position.x < 22.);
}

#[test]
fn unattended_traffic_cannot_cross_a_wall() {
    use movara_core::TrafficModelPreset::*;
    for model in [MovaraNative, IdmStandard, Krauss, CarlaTm] {
        let mut net = road();
        net.static_objects.push(StaticObject {
            kind: StaticKind::Building,
            start: [24., -4., 0.],
            end: Some([24., 0., 0.]),
            width: 0.16,
            height: 8.,
        });
        let mut w = spawn(net, 12.);
        w.set_traffic_model(model).unwrap();
        let mut seen = false;
        for _ in 0..60 {
            w.step(0.05).unwrap();
            assert!(w.impacts().is_empty());
            if let Some(hit) = w.static_stops().get(&1) {
                assert_eq!(hit.kind, StaticKind::Building);
                assert_eq!(
                    w.wait_trace(1).unwrap().vehicles[0].cause,
                    movara_core::simulation::WaitCause::StaticContact {
                        object: StaticKind::Building,
                        object_index: hit.object_index,
                    }
                );
                seen = true;
            }
            let car = &w.vehicles()[0];
            let nose = car.pose.position.x + VehicleModel::ModelY.dimensions().0 / 2.;
            assert!(nose <= 23.92, "{model:?} {nose}");
        }
        assert!(w.vehicles()[0].pose.position.x > 20.);
        if model == MovaraNative {
            assert!(seen);
        }
    }
}
