"""Controller regressions. Run with python -m unittest discover -s scripts."""

import unittest
from math import cos, pi, sin

from drive_route import ControlledPath, RouteRules


def bus(points):
    road = {
        "key": {"road_id": "1", "lane_id": -1},
        "kind": "driving",
        "is_junction_lane": False,
        "travel_path": [{"x": x, "y": y} for x, y in points],
    }
    view = {"signals": [], "road_surfaces": [road]}
    path = ControlledPath(view, "1:-1", [], RouteRules(speed=5.0))
    path.length, path.width, path.wheelbase = 10.49, 2.55, 5.7
    path.entity = 1
    return path


def van(x, y, z=0, yaw=0, speed=4.167):
    return {
        "id": 2,
        "kind": "Vehicle",
        "pose": {"position": {"x": x, "y": y, "z": z}, "yaw": yaw},
        "speed": speed,
        "linear_velocity": {"x": cos(yaw) * speed, "y": sin(yaw) * speed},
        "footprint": {"Rectangle": {"length": 5.22, "width": 1.88}},
    }


class MergingTests(unittest.TestCase):
    def setUp(self):
        points = []
        for x in range(121):
            f = min(1, x / 86)
            points.append((x, -3.3 * f * f * (3 - 2 * f)))
        self.path = bus(points)
        self.path.merges.append((0, 86))

    def allowed(self, dx, y, speed):
        car = van(18 + dx, y, speed=speed)
        return self.path.controls(18, -0.37, 0, 4.5, -0.038, 18, [car])[2]

    def test_waits_for_second_faster_vehicle_behind(self):
        self.assertLess(self.allowed(-27, -3.3, 13), 3)
        self.assertLess(self.allowed(-2, -3.3, 4.5), 3)

    def test_does_not_yield_to_traffic_in_unaffected_lanes(self):
        self.assertEqual(self.allowed(-27, 3.3, 13), 5)
        self.assertEqual(self.allowed(-27, -6.6, 13), 5)
        self.assertEqual(self.allowed(-36, -3.3, 5), 5)
        self.assertEqual(self.allowed(-27, -3.3, 2.5), 5)

    def test_overtaker_ahead_is_not_a_stationary_obstacle(self):
        self.assertGreaterEqual(self.allowed(10, -3.3, 13), 4.5)
        self.assertLess(self.allowed(10, -3.3, 0), 4.5)
        self.assertLess(self.allowed(8, -1.0, 1.5), 4.5)


class CrossingTests(unittest.TestCase):
    def setUp(self):
        self.path = bus([(0, -15), (0, 60)])

    def allowed(self, other, speed=5):
        return self.path.controls(0, 0, 0, speed, pi / 2, 15, [other])[2]

    def test_bus_leaves_room_for_a_committed_oncoming_turn(self):
        # The front corner of a left-turning car reaches the bus lane well
        # before its linear velocity alone would predict a crossing.
        other = van(-6.9, 18.4, yaw=-pi / 2 + 0.025, speed=3.55)
        other.update(left_blinker=True, angular_velocity={"z": 0.25})
        self.assertLess(self.allowed(other, 6.1), 1)
        # Neither a parked car, a blinker alone, nor a turn away should block it.
        self.assertEqual(self.allowed(dict(other, speed=0)), 5)
        self.assertEqual(self.allowed(dict(other, angular_velocity={"z": 0})), 5)
        self.assertEqual(self.allowed(dict(other, left_blinker=False)), 5)
        self.assertEqual(self.allowed(dict(other, angular_velocity={"z": -0.25})), 5)
        other["pose"]["position"]["x"] = -16
        self.assertEqual(self.allowed(other), 5)

    def test_brakes_before_vehicle_enters_our_lane(self):
        self.assertLess(self.allowed(van(-8, 11)), 4)
        self.assertLess(self.allowed(van(8, 11, yaw=pi)), 4)
        self.assertLess(self.allowed(van(-7, 6), speed=0), 1)

    def test_only_simultaneous_overlap_counts(self):
        for vehicle in [
            van(8, 11),
            van(-8, 11, z=6),
            van(-8, 30),
            van(-8, 11, yaw=pi / 2),
            van(-8, 11, speed=0),
        ]:
            with self.subTest(vehicle=vehicle):
                self.assertEqual(self.allowed(vehicle), 5)
        self.assertEqual(self.allowed(van(0, 8, yaw=pi / 2, speed=0)), 0)

    def test_outer_front_of_bus_turning_right(self):
        arc = [
            (12 * (1 - cos(i * pi / 120)), 12 * sin(i * pi / 120)) for i in range(61)
        ]
        path = bus([(0, -15), *arc, (60, 12)])

        # The van stays on the far side of the receiving road. The overhang
        # still occupies its lane as the rear wheels round the corner.
        def speed(x, y):
            return path.controls(0.25, 2.5, 0, 3.35, 1.47, 17.5, [van(x, y)])[2]

        self.assertLess(speed(-5, 15.5), 3.35)
        self.assertGreater(speed(-5, 19), 3.35)

    def test_left_turn_waits_before_entering_the_oncoming_lane(self):
        curve = [(-6 * (1 - cos(i * pi / 120)), 6 * sin(i * pi / 120)) for i in range(61)]
        path = bus([(0, -15), *curve, (-32, 6)])
        path.length, path.width, path.wheelbase = 4.39, 1.85, 2.8

        def speed(advance, distance, x=-7.1):
            angle = advance / 6
            other = van(x, distance, yaw=-pi / 2, speed=4.2)
            other["footprint"]["Rectangle"] = {"length": 10.49, "width": 2.55}
            return path.controls(
                -6 * (1 - cos(angle)), 6 * sin(angle), 0, 3.25, pi / 2 + angle,
                15 + advance, [other],
            )[2]

        # Both vehicles are still parallel. Waiting until their headings
        # cross would let the turning car's nose block the approaching bus.
        self.assertLess(speed(0, 27), 3.25)
        self.assertLess(speed(4, 22), 1.5)
        self.assertEqual(speed(6, 19), 0)
        self.assertEqual(speed(0, 39), 5)
        self.assertEqual(speed(0, 27, x=7.1), 5)
        self.assertEqual(speed(0, -6), 5)


if __name__ == "__main__":
    unittest.main()
