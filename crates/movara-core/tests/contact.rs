use movara_core::{Footprint, Pose3, are_vertically_separated, contact::footprints_overlap};
#[test]
fn tangency_and_separation_are_symmetric() {
    let rect = Footprint::Rectangle {
        length: 4.,
        width: 2.,
    };
    let disk = Footprint::Circle { radius: 0.5 };
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};
    for (a, b, yaw, edge) in [
        (rect, rect, 0., 4.),
        (disk, disk, 0., 1.),
        (rect, disk, 0., 2.5),
        (rect, rect, FRAC_PI_2, 3.),
        (disk, rect, FRAC_PI_2, 1.5),
        (rect, rect, FRAC_PI_4, 2. + 3. * FRAC_PI_4.cos()),
    ] {
        for (offset, hit) in [(-0.001, true), (0., true), (0.001, false)] {
            let p = Pose3::planar(0., 0., 0.);
            let q = Pose3::planar(edge + offset, 0., yaw);
            assert_eq!(
                footprints_overlap(a, p, b, q),
                hit,
                "{a:?} {b:?} yaw {yaw} offset {offset}"
            );
            assert_eq!(footprints_overlap(b, q, a, p), hit);
        }
    }
    for (z, separate) in [
        (1.499, false),
        (1.5, false),
        (1.501, true),
        (-1., false),
        (-1.001, true),
    ] {
        assert_eq!(are_vertically_separated(0., 1.5, z, 1.), separate);
        assert_eq!(are_vertically_separated(z, 1., 0., 1.5), separate);
    }
}
