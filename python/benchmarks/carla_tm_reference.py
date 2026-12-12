"""Record a controlled CARLA 1.0 TM trace on a dedicated, empty Town10HD_Opt server."""

import argparse
import csv
import sys

import carla


def record(client, port, output, parked=False):
    world = client.get_world()
    road = world.get_map()
    if not road.name.endswith('/Town10HD_Opt') or world.get_actors().filter('vehicle.*'):
        raise RuntimeError('Use a dedicated empty Town10HD_Opt world')
    original = world.get_settings()
    if original.synchronous_mode:
        raise RuntimeError('Expected an idle asynchronous server')
    settings = world.get_settings()
    settings.synchronous_mode = True
    settings.fixed_delta_seconds = 0.05
    settings.no_rendering_mode = True
    tm = client.get_trafficmanager(port)
    writer = csv.writer(output, lineterminator='\n')
    if parked:
        writer.writerow(
            ['margin_m', 'tick', 'speed_mps', 'throttle', 'brake', 'travel_m', 'gap_m', 'length_m']
        )
    else:
        writer.writerow(['case', 'tick', 'limit_kmh', 'speed_mps', 'throttle', 'brake', 'travel_m'])
    try:
        world.apply_settings(settings)
        tm.set_synchronous_mode(True)
        start = road.get_spawn_points()[82]
        if road.get_waypoint(start.location).road_id != 7:
            raise RuntimeError('Spawn points changed')
        bp = world.get_blueprint_library().find('vehicle.tesla.model3')
        if parked:
            record_approach(world, road, start, tm, port, bp, writer)
            return
        for name, percent, target in [
            ('limit', 0, None),
            ('slower', 20, None),
            ('fixed', 0, 18),
            ('brake', 0, None),
        ]:
            tm.set_random_device_seed(42)
            car = world.spawn_actor(bp, start)
            try:
                car.apply_control(carla.VehicleControl(brake=1.0))
                for _ in range(30):
                    world.tick()
                origin = car.get_location()
                car.set_autopilot(True, port)
                tm.auto_lane_change(car, False)
                tm.vehicle_percentage_speed_difference(car, percent)
                if target is not None:
                    tm.set_desired_speed(car, target)
                for tick in range(120):
                    if name == 'brake' and tick == 80:
                        tm.set_desired_speed(car, 0)
                    world.tick()
                    cmd = car.get_control()
                    values = [
                        car.get_speed_limit(),
                        car.get_velocity().length(),
                        cmd.throttle,
                        cmd.brake,
                        origin.distance(car.get_location()),
                    ]
                    writer.writerow([name, tick, *(f'{n:.7f}' for n in values)])
            finally:
                car.destroy()
                world.tick()
    finally:
        tm.set_synchronous_mode(False)
        world.apply_settings(original)


def record_approach(world, road, start, tm, port, bp, writer):
    """Place an identical parked vehicle 30 m ahead and record the approach to rest."""
    front = road.get_waypoint(start.location).next(30.0)[0].transform
    front.location.z = start.location.z
    lead = world.spawn_actor(bp, front)
    try:
        lead.apply_control(carla.VehicleControl(hand_brake=True))
        for _ in range(20):
            world.tick()
        for margin in (2.0, 4.0):
            tm.set_random_device_seed(42)
            car = world.spawn_actor(bp, start)
            try:
                car.apply_control(carla.VehicleControl(brake=1.0))
                for _ in range(30):
                    world.tick()
                origin = car.get_location()
                length = 2 * car.bounding_box.extent.x
                car.set_autopilot(True, port)
                tm.auto_lane_change(car, False)
                tm.vehicle_percentage_speed_difference(car, 0)
                tm.distance_to_leading_vehicle(car, margin)
                for tick in range(200):
                    world.tick()
                    cmd = car.get_control()
                    values = [
                        car.get_velocity().length(),
                        cmd.throttle,
                        cmd.brake,
                        origin.distance_2d(car.get_location()),
                        lead.get_location().distance_2d(car.get_location()) - length,
                        length,
                    ]
                    writer.writerow([margin, tick, *(f'{n:.7f}' for n in values)])
            finally:
                car.destroy()
                world.tick()
    finally:
        lead.destroy()
        world.tick()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--port', type=int, default=26371)
    parser.add_argument('--tm-port', type=int, default=26375)
    parser.add_argument('--parked', action='store_true')
    args = parser.parse_args()
    connection = carla.Client('127.0.0.1', args.port)
    connection.set_timeout(10)
    record(connection, args.tm_port, sys.stdout, args.parked)
