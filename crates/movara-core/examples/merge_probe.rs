//! Replay three-car observations on a straight road. The end of the broken
//! stripe varies independently of the road end. See docs/zh/core/validation.md.
use movara_core::{
    RoadNetwork, TrafficModelPreset, World, WorldConfig, parse_xodr,
    simulation::population::{Location, PlacedVehicle, Population},
};
use std::{error::Error, io};

const START: f64 = 200.;
const WIDTH: f64 = 3.66;
const DT: f64 = 0.05;

fn road(room: f64) -> Result<RoadNetwork, Box<dyn Error>> {
    let end = START + room;
    let doc = parse_xodr(&format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
    <road id="1" length="700" junction="-1">
    <planView><geometry s="0" x="0" y="0" hdg="0" length="700"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
    <lane id="-1" type="driving"><width sOffset="0" a="{WIDTH}" b="0" c="0" d="0"/>
    <roadMark sOffset="0" type="broken" laneChange="both"/>
    <roadMark sOffset="{end}" type="solid" laneChange="none"/>
    <speed sOffset="0" max="30" unit="m/s"/></lane>
    <lane id="-2" type="driving"><width sOffset="0" a="{WIDTH}" b="0" c="0" d="0"/>
    <speed sOffset="0" max="30" unit="m/s"/></lane>
    </right></laneSection></lanes></road></OpenDRIVE>"#
    ))?;
    Ok(RoadNetwork::from_xodr(&doc, 2.5)?)
}

fn main() -> Result<(), Box<dyn Error>> {
    let roads = [105., 140., 200.].map(|room| road(room).map(|net| (room, net)));
    let roads = roads.into_iter().collect::<Result<Vec<_>, _>>()?;
    println!("case,room_m,start_s,cross_s,finish_s,rear_delta_mps,peak_decel_mps2,impacts");
    for line in io::stdin().lines() {
        let line = line?;
        let mut fields = line.split_whitespace();
        let name = fields.next().ok_or("missing case")?;
        let values = fields
            .map(str::parse::<f64>)
            .collect::<Result<Vec<_>, _>>()?;
        let &[side, front, rear, v, vf, vr] = values.as_slice() else {
            return Err("expected side, two gaps and three speeds".into());
        };
        if side.abs() != 1. || values[1..].iter().any(|x| !x.is_finite() || *x < 0.) {
            return Err("invalid direction, gap or speed".into());
        }
        for (room, net) in &roads {
            let result = replay(net, [side, front, rear, v, vf, vr])?;
            let time = |v: Option<f64>| v.map(|t| format!("{t:.2}")).unwrap_or_default();
            println!(
                "{name},{room},{},{},{},{:.3},{:.3},{}",
                time(result.start),
                time(result.cross),
                time(result.finish),
                result.delta,
                result.peak,
                result.impacts
            );
        }
    }
    Ok(())
}

struct Observation {
    start: Option<f64>,
    cross: Option<f64>,
    finish: Option<f64>,
    delta: f64,
    peak: f64,
    impacts: usize,
}

fn replay(
    net: &RoadNetwork,
    [side, front, rear, v, vf, vr]: [f64; 6],
) -> Result<Observation, Box<dyn Error>> {
    let target = if side < 0. { -1 } else { -2 };
    let config = WorldConfig {
        traffic_model: TrafficModelPreset::MovaraNative,
        target_vehicle_count: 0,
        target_cyclist_count: Some(0),
        heterogeneity: 0.,
        cruise_speed_mps: v.max(vf).max(vr),
        ..Default::default()
    };
    let key = |id| {
        net.driving_lanes
            .iter()
            .find(|l| l.key.lane_id == id)
            .unwrap()
            .key
            .clone()
    };
    let car = |name: &str, lane, x, speed_mps| PlacedVehicle {
        model: None,
        headsign: None,
        name: name.into(),
        start: Location {
            key: key(lane),
            x,
            y: (f64::from(lane) + 0.5) * WIDTH,
        },
        speed_mps,
        exit: Some(key(target)),
        stops: None,
        curb_stop: None,
    };
    let pop = Population {
        vehicles: vec![
            car("merge", -3 - target, START, v),
            car("front", target, START + config.vehicle_length + front, vf),
            car("rear", target, START - config.vehicle_length - rear, vr),
        ],
        ..Default::default()
    };
    let mut world = World::new_with_population(net.clone(), config, 1, vec![], &pop, (vec![], 20))?;
    let id = world.vehicles()[0].id;
    let follower = world.vehicles()[2].id;
    let mut start = None;
    let mut cross = None;
    let mut finish = None;
    let mut peak = 0_f64;
    let mut impacts = 0;
    let mut speed = vr;
    for tick in 1..=120 {
        world.step(DT)?;
        impacts += world.impacts().len();
        let get = |id| {
            world
                .vehicles()
                .iter()
                .find(|c| c.id == id)
                .ok_or("vehicle left road")
        };
        let a = get(id)?;
        let t = tick as f64 * DT;
        if a.lane_change.is_some() {
            start.get_or_insert(t);
        }
        if (a.pose.position.y + WIDTH) * side < 0. {
            cross.get_or_insert(t);
        }
        if net.driving_lanes[a.lane_index].key.lane_id == target {
            finish.get_or_insert(t);
        }
        let next = get(follower)?.speed;
        peak = peak.max((speed - next) / DT);
        speed = next;
    }
    Ok(Observation {
        start,
        cross,
        finish,
        delta: speed - vr,
        peak,
        impacts,
    })
}

#[test]
fn native_rear_car_does_not_brake_for_a_distant_solid_line() {
    let mut deltas = Vec::new();
    for room in [105., 140.] {
        let result = replay(
            &road(room).unwrap(),
            [-1., 63.29, 41.026, 17.108, 16.255, 18.879],
        )
        .unwrap();
        assert_eq!(result.impacts, 0);
        assert!(result.cross.unwrap() < result.finish.unwrap());
        assert!(result.delta > -2.5, "room {room}: {}", result.delta);
        deltas.push(result.delta);
    }
    assert!((deltas[0] - deltas[1]).abs() < 0.5);
}
