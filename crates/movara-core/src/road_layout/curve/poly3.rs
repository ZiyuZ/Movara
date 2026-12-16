//! Convert legacy OpenDRIVE v(u) cubics to normalized paramPoly3 primitives.
use super::{CubicPoly, GAUSS_LEGENDRE_16, PlanGeometry, PlanGeometryKind, STATION_TOLERANCE};

impl CubicPoly {
    fn integral(self, a: f64, b: f64) -> f64 {
        let half = (b - a) * 0.5;
        let speed = |u| self.deriv(u).hypot(1.);
        let mut sum = 0.;
        for (x, weight) in GAUSS_LEGENDRE_16 {
            sum += weight * (speed(a + half * (1. - x)) + speed(a + half * (1. + x)));
        }
        half * sum
    }

    fn arc_length(self, a: f64, b: f64, whole: f64, depth: u8) -> Result<f64, &'static str> {
        let m = a.midpoint(b);
        let left = self.integral(a, m);
        let right = self.integral(m, b);
        let sum = left + right;
        if sum.is_finite() && (sum - whole).abs() <= 1e-12 * sum {
            return Ok(sum);
        }
        if !sum.is_finite() || depth == 0 {
            return Err("poly3 arc length failed to converge");
        }
        Ok(self.arc_length(a, m, left, depth - 1)? + self.arc_length(m, b, right, depth - 1)?)
    }

    /// The source length is an arc length, not the extent in local u.
    /// ds/du >= 1 guarantees a unique solution between zero and length.
    fn end_u(self, length: f64) -> Result<f64, &'static str> {
        let (mut lo, mut hi) = (0_f64, length);
        for _ in 0..80 {
            let u = lo.midpoint(hi);
            let residual = self.arc_length(0., u, self.integral(0., u), 24)? - length;
            if residual.abs() <= (length * 1e-12).min(STATION_TOLERANCE / 16.) {
                return Ok(u);
            }
            if residual < 0. {
                lo = u;
            } else {
                hi = u;
            }
        }
        Err("poly3 arc length inversion failed to converge")
    }

    // The shape is exact. Bound the additional station error of using a
    // linear parameter per piece by max |s''| Δu² / 8, s'' = v' v'' / hypot(1,v').
    fn station_error(self, a: f64, b: f64) -> f64 {
        let mut slope = self.deriv(a).abs().max(self.deriv(b).abs());
        if self.d != 0. {
            let vertex = -self.c / (3. * self.d);
            if (a..b).contains(&vertex) {
                slope = slope.max(self.deriv(vertex).abs());
            }
        }
        let second = |u: f64| (2. * self.c + 6. * self.d * u).abs();
        second(a).max(second(b)) * slope / slope.hypot(1.) * (b - a).powi(2) / 8.
    }

    pub(crate) fn convert_poly3(
        self,
        [x, y, hdg]: [f64; 3],
        start: f64,
        length: f64,
        out: &mut Vec<PlanGeometry>,
    ) -> Result<(), &'static str> {
        let end = self.end_u(length)?;
        let (sin, cos) = hdg.sin_cos();
        let mut s = start;
        let mut intervals = vec![(0., end)];
        let count = out.len();
        while let Some((a, b)) = intervals.pop() {
            let error = self.station_error(a, b);
            if !error.is_finite() || out.len() - count >= 65536 {
                return Err("poly3 cannot meet the station tolerance within the conversion budget");
            }
            if error > STATION_TOLERANCE * 0.5 {
                let mid = a.midpoint(b);
                if mid == a || mid == b {
                    return Err("poly3 station subdivision reached floating-point precision");
                }
                intervals.extend([(mid, b), (a, mid)]);
                continue;
            }
            let mut next = s + self.integral(a, b);
            if b == end {
                if (next - (start + length)).abs() > STATION_TOLERANCE * 0.25 {
                    return Err("poly3 has inconsistent integrated arc lengths");
                }
                next = start + length;
            }
            // Substitute u = a + (b-a)p and rotate into the tangent frame.
            let du = b - a;
            let v = self.eval(a);
            let slope = self.deriv(a);
            let turn = slope.atan();
            let (st, ct) = turn.sin_cos();
            let c = (self.c + 3. * self.d * a) * du.powi(2);
            let d = self.d * du.powi(3);
            let px = x + a * cos - v * sin;
            let py = y + a * sin + v * cos;
            let b_u = du * slope.hypot(1.);
            if next <= s || ![next, px, py, c, d, b_u].iter().all(|x| x.is_finite()) {
                return Err("poly3 cannot be represented at the source coordinates");
            }
            out.push(PlanGeometry {
                s,
                x: px,
                y: py,
                hdg: hdg + turn,
                length: next - s,
                kind: PlanGeometryKind::ParamPoly3 {
                    a_u: 0.,
                    b_u,
                    c_u: c * st,
                    d_u: d * st,
                    a_v: 0.,
                    b_v: 0.,
                    c_v: c * ct,
                    d_v: d * ct,
                    arc_length_range: false,
                },
            });
            s = next;
        }
        Ok(())
    }
}
