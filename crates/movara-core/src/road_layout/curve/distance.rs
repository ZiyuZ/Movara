//! Arc length of a directed lane in plan view. Integrate each smooth part
//! separately so a change of road primitive or width has a one-sided derivative.
use super::*;

/// A quadratic approximation to |d center_xy / d road_s| on the unit interval.
/// Store the primitive in increasing road order, also for reverse traffic.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Span {
    road: [f64; 2],
    distance: [f64; 2],
    rate: [f64; 3],
}

impl Span {
    fn speed(&self, t: f64) -> f64 {
        let [a, b, c] = self.rate;
        a + t * (b + t * c)
    }

    fn integral(&self, t: f64) -> f64 {
        let [a, b, c] = self.rate;
        t * (a + t * (b * 0.5 + t * c / 3.))
    }

    fn increasing_distance(&self, road: f64) -> f64 {
        let ds = road - self.road[0];
        if self.rate[1] == 0. && self.rate[2] == 0. {
            return self.distance[0] + ds * self.rate[0];
        }
        let width = self.road[1] - self.road[0];
        self.distance[0] + width * self.integral(ds / width)
    }

    fn road_at(&self, distance: f64) -> f64 {
        if distance == self.distance[0] {
            return self.road[0];
        }
        if distance == self.distance[1] {
            return self.road[1];
        }
        let ds = distance - self.distance[0];
        if self.rate[1] == 0. && self.rate[2] == 0. {
            return self.road[0] + ds / self.rate[0];
        }
        // Safeguarded Newton inversion. Near a stationary endpoint, keep a
        // bracket even when the linear initial guess has a tiny derivative.
        let width = self.road[1] - self.road[0];
        let (mut lo, mut hi) = (0., 1.);
        let mut t = ds / (self.distance[1] - self.distance[0]);
        for _ in 0..52 {
            let residual = width * self.integral(t) - ds;
            if residual.abs() <= 1e-12 {
                break;
            }
            if residual > 0. {
                hi = t;
            } else {
                lo = t;
            }
            let next = t - residual / (width * self.speed(t));
            t = if next > lo && next < hi {
                next
            } else {
                0.5 * (lo + hi)
            };
        }
        self.road[0] + t * width
    }

    fn monotone(&self) -> bool {
        let [a, b, c] = self.rate;
        let vertex = -0.5 * b / c;
        a >= -1e-12
            && self.speed(1.) >= -1e-12
            && !(c > 0. && (0.0..1.).contains(&vertex) && self.speed(vertex) <= 0.)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct LaneDistances(Vec<Span>);

impl LaneDistances {
    pub fn compile(road: &RoadSpec, path: &LanePath) -> Result<Self, CoreError> {
        // Exporters can round a plan seam and the corresponding width
        // breakpoint to adjacent floating-point values. Keep exact endpoints.
        let eps = 32. * f64::EPSILON * path.section_end.max(1.);
        let mut knots = vec![path.section_start];
        knots.extend(
            road.geometries
                .iter()
                .map(|g| g.s)
                .chain(road.active_shifts().iter().map(|p| p.s))
                .chain(path.offsets.iter().map(|p| p.s0))
                .chain(road.lateral_surface.stations())
                .chain(road.bank_angles.iter().map(|p| p.s0))
                .filter(|&s| s > path.section_start + eps && s < path.section_end - eps),
        );
        knots.sort_by(f64::total_cmp);
        knots.dedup_by(|a, b| (*a - *b).abs() <= eps);
        knots.push(path.section_end);
        let mut table = Self(Vec::new());
        let rate = |s| {
            let p = road.axis().evaluate(s)?;
            let offset = path.offset(&p, &road.lateral_surface, s, s)?;
            Ok((p.speed - offset.d * p.omega).hypot(offset.lateral))
        };
        for pair in knots.windows(2) {
            table
                .append(pair[0], pair[1], &rate, 0)
                .map_err(|e| map_error(format!("road {}: {e}", road.id)))?;
        }
        Ok(table)
    }

    fn append(
        &mut self,
        start: f64,
        end: f64,
        rate: &impl Fn(f64) -> Result<f64, CoreError>,
        depth: usize,
    ) -> Result<(), CoreError> {
        let width = end - start;
        let at = |t: f64| rate(start + width * t);
        // Interpolation at three Gauss-Legendre nodes makes the integral a
        // fifth-degree accurate quadrature without sampling across a seam.
        let h = 0.5 * (3.0_f64 / 5.).sqrt();
        let (l, m, r) = (at(0.5 - h)?, at(0.5)?, at(0.5 + h)?);
        let slope = (r - l) / (2. * h);
        let c = ((l - m) + (r - m)) / (2. * h * h);
        let before = self.length();
        let mut span = Span {
            road: [start, end],
            distance: [before, before],
            rate: [m - slope * 0.5 + c * 0.25, slope - c, c],
        };
        let length = width * span.integral(1.);
        span.distance[1] += length;
        let mut accurate = span.monotone();
        for t in [0.025, 0.3, 0.7, 0.975] {
            let error = (span.speed(t) - at(t)?).abs();
            accurate &= error * width <= 1e-7 * width.min(1.) + 1e-11;
        }
        if !accurate && depth < 28 && self.0.len() < 65536 {
            let mid = start + width * 0.5;
            self.append(start, mid, rate, depth + 1)?;
            return self.append(mid, end, rate, depth + 1);
        }
        if !accurate || !length.is_finite() || span.distance[1] <= before {
            return Err(map_error(format!(
                "Invalid lane arc length over road stations {start}..{end}"
            )));
        }
        self.0.push(span);
        Ok(())
    }

    pub fn length(&self) -> f64 {
        self.0.last().map_or(0., |p| p.distance[1])
    }

    pub fn road_start(&self) -> f64 {
        self.0[0].road[0]
    }

    pub fn lane_s(&self, road_s: f64, forward: bool) -> f64 {
        let i = self.0.partition_point(|p| p.road[1] <= road_s);
        let s = self
            .0
            .get(i)
            .map_or(self.length(), |p| p.increasing_distance(road_s));
        if forward { s } else { self.length() - s }
    }

    pub fn road_s(&self, lane_s: f64, forward: bool) -> f64 {
        let s = if forward {
            lane_s
        } else {
            self.length() - lane_s
        };
        let i = self.0.partition_point(|p| p.distance[1] < s);
        self.0[i.min(self.0.len() - 1)].road_at(s)
    }

    pub fn validate(&self, path: &LanePath) -> Result<(), CoreError> {
        let mut previous = (path.section_start, 0.);
        for p in &self.0 {
            if previous != (p.road[0], p.distance[0])
                || !p.monotone()
                || p.road[0] >= p.road[1]
                || p.distance[0] >= p.distance[1]
                || (p.increasing_distance(p.road[1]) - p.distance[1]).abs() > 1e-8
            {
                return Err(map_error("Invalid lane distance span"));
            }
            previous = (p.road[1], p.distance[1]);
        }
        if self.0.is_empty() || previous.0 != path.section_end {
            return Err(map_error("Incomplete lane distance table"));
        }
        Ok(())
    }
}
