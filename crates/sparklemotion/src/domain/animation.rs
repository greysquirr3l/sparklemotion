//! Animation timing: easing functions and where an animation is at a given time, after the Web
//! Animations model (CSS transitions and `@keyframes` both use it).
//!
//! Everything is a pure function of the time passed in, so the same clock value always gives
//! the same progress.

/// Where a step happens in a `steps()` easing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum StepPosition {
    /// `jump-start` (`start`): the first jump is at the start.
    JumpStart,
    /// `jump-end` (`end`, the default): the last jump is at the end.
    JumpEnd,
    /// `jump-none`: no jump at either end.
    JumpNone,
    /// `jump-both`: a jump at each end.
    JumpBoth,
}

/// A timing function.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Easing {
    /// `linear`.
    Linear,
    /// `cubic-bezier(x1, y1, x2, y2)`; `ease` and its relatives are named instances.
    CubicBezier {
        /// The first control point's x, in 0..=1.
        x1: f64,
        /// The first control point's y.
        y1: f64,
        /// The second control point's x, in 0..=1.
        x2: f64,
        /// The second control point's y.
        y2: f64,
    },
    /// `steps(count, position)`.
    Steps {
        /// The number of intervals, at least 1 (2 for `jump-none`).
        count: u32,
        /// Where the jumps are.
        position: StepPosition,
    },
}

impl Easing {
    /// `ease`.
    pub const EASE: Self = Self::bezier(0.25, 0.1, 0.25, 1.0);
    /// `ease-in`.
    pub const EASE_IN: Self = Self::bezier(0.42, 0.0, 1.0, 1.0);
    /// `ease-out`.
    pub const EASE_OUT: Self = Self::bezier(0.0, 0.0, 0.58, 1.0);
    /// `ease-in-out`.
    pub const EASE_IN_OUT: Self = Self::bezier(0.42, 0.0, 0.58, 1.0);

    const fn bezier(x1: f64, y1: f64, x2: f64, y2: f64) -> Self {
        Self::CubicBezier { x1, y1, x2, y2 }
    }

    /// The eased value of input progress `t`. `before` is true in an animation's before phase,
    /// which moves a `steps()` jump that falls exactly on `t` back by one, as the spec says.
    ///
    /// ```
    /// use sparklemotion::domain::animation::{Easing, StepPosition};
    ///
    /// assert_eq!(Easing::Linear.ease(0.3, false), 0.3);
    /// let steps = Easing::Steps { count: 4, position: StepPosition::JumpEnd };
    /// assert_eq!(steps.ease(0.3, false), 0.25);
    /// assert!((Easing::EASE.ease(0.5, false) - 0.8024).abs() < 1e-4);
    /// ```
    #[must_use]
    pub fn ease(self, t: f64, before: bool) -> f64 {
        match self {
            Self::Linear => t,
            Self::CubicBezier { x1, y1, x2, y2 } => cubic_bezier(x1, y1, x2, y2, t),
            Self::Steps { count, position } => steps(count, position, t, before),
        }
    }
}

/// `steps()` as CSS Easing Functions level 1 defines it.
fn steps(count: u32, position: StepPosition, t: f64, before: bool) -> f64 {
    let n = f64::from(count.max(1));
    let jumps = match position {
        StepPosition::JumpStart | StepPosition::JumpEnd => n,
        StepPosition::JumpBoth => n + 1.0,
        StepPosition::JumpNone => (n - 1.0).max(1.0),
    };
    let scaled = t * n;
    let mut step = scaled.floor();
    if matches!(position, StepPosition::JumpStart | StepPosition::JumpBoth) {
        step += 1.0;
    }
    if before && scaled.fract() == 0.0 {
        step -= 1.0;
    }
    if t >= 0.0 && step < 0.0 {
        step = 0.0;
    }
    if t <= 1.0 && step > jumps {
        step = jumps;
    }
    step / jumps
}

/// The y of the curve through (0,0), (x1,y1), (x2,y2), (1,1) at x = `x`. Outside 0..=1 it
/// continues along the tangent at the nearer end, as CSS extrapolates.
fn cubic_bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    const EPSILON: f64 = 1e-9;
    // Bernstein coefficients of one coordinate: a t^3 + b t^2 + c t.
    let coefficients = |p1: f64, p2: f64| {
        let c = 3.0 * p1;
        let b = 3.0f64.mul_add(p2 - p1, -c);
        (1.0 - c - b, b, c)
    };
    let (ax, bx, cx) = coefficients(x1, x2);
    let (ay, by, cy) = coefficients(y1, y2);
    let sample = |a: f64, b: f64, c: f64, t: f64| (a.mul_add(t, b).mul_add(t, c)) * t;
    let slope = |a: f64, b: f64, c: f64, t: f64| (3.0 * a).mul_add(t * t, (2.0 * b).mul_add(t, c));
    if x <= 0.0 {
        let gradient = if x1 > 0.0 {
            y1 / x1
        } else if y1 == 0.0 && x2 > 0.0 {
            y2 / x2
        } else {
            0.0
        };
        return gradient * x;
    }
    if x >= 1.0 {
        let gradient = if x2 < 1.0 {
            (y2 - 1.0) / (x2 - 1.0)
        } else if (y2 - 1.0).abs() < f64::EPSILON && x1 < 1.0 {
            (y1 - 1.0) / (x1 - 1.0)
        } else {
            0.0
        };
        return gradient.mul_add(x - 1.0, 1.0);
    }
    // Newton's method from t = x, which converges for most curves; bisection when it stalls.
    let mut t = x;
    for _ in 0..8 {
        let error = sample(ax, bx, cx, t) - x;
        if error.abs() < EPSILON {
            return sample(ay, by, cy, t);
        }
        let d = slope(ax, bx, cx, t);
        if d.abs() < 1e-6 {
            break;
        }
        t -= error / d;
    }
    let (mut low, mut high) = (0.0, 1.0);
    t = x;
    for _ in 0..64 {
        let value = sample(ax, bx, cx, t);
        if (value - x).abs() < EPSILON {
            break;
        }
        if value < x {
            low = t;
        } else {
            high = t;
        }
        t = f64::midpoint(low, high);
    }
    sample(ay, by, cy, t)
}

/// `animation-direction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Direction {
    /// `normal`.
    #[default]
    Normal,
    /// `reverse`.
    Reverse,
    /// `alternate`: odd iterations run backwards.
    Alternate,
    /// `alternate-reverse`: even iterations run backwards.
    AlternateReverse,
}

/// `animation-fill-mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Fill {
    /// `none`: no effect outside the active interval.
    #[default]
    None,
    /// `forwards`: the end value holds after it.
    Forwards,
    /// `backwards`: the start value applies during the delay.
    Backwards,
    /// `both`.
    Both,
}

/// An animation's timing: everything but its keyframes.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Timing {
    /// One iteration's length in seconds, at least 0.
    pub duration: f64,
    /// Seconds before the first iteration starts; negative starts part way through.
    pub delay: f64,
    /// How many iterations; `f64::INFINITY` for `infinite`.
    pub iterations: f64,
    /// Which way each iteration runs.
    pub direction: Direction,
    /// Whether it has an effect before and after its active interval.
    pub fill: Fill,
    /// The timing function applied across each iteration.
    pub easing: Easing,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            duration: 0.0,
            delay: 0.0,
            iterations: 1.0,
            direction: Direction::Normal,
            fill: Fill::None,
            easing: Easing::Linear,
        }
    }
}

/// Where an animation is: its eased progress through the current iteration, and which
/// iteration that is.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Progress {
    /// The eased progress, normally 0..=1 (a cubic-bezier can overshoot).
    pub value: f64,
    /// The iteration, counting from 0.
    pub iteration: f64,
}

impl Timing {
    /// The length of all iterations together.
    #[must_use]
    pub fn active_duration(&self) -> f64 {
        if self.duration <= 0.0 || self.iterations <= 0.0 {
            0.0
        } else {
            self.duration * self.iterations
        }
    }

    /// When the animation stops having a changing effect: its delay plus its active duration.
    #[must_use]
    pub fn end_time(&self) -> f64 {
        (self.delay + self.active_duration()).max(0.0)
    }

    /// Where the animation is `local` seconds after it started. `None` when it has no effect
    /// then: before its delay or after its end without the matching fill mode.
    ///
    /// ```
    /// use sparklemotion::domain::animation::{Direction, Fill, Timing};
    ///
    /// let timing = Timing {
    ///     duration: 2.0,
    ///     iterations: 2.0,
    ///     direction: Direction::Alternate,
    ///     fill: Fill::Forwards,
    ///     ..Timing::default()
    /// };
    /// assert_eq!(timing.progress(0.5).map(|p| p.value), Some(0.25));
    /// assert_eq!(timing.progress(2.5).map(|p| p.value), Some(0.75), "the second runs back");
    /// assert_eq!(timing.progress(9.0).map(|p| p.value), Some(0.0), "held where it ended");
    /// ```
    #[must_use]
    pub fn progress(&self, local: f64) -> Option<Progress> {
        let active_duration = self.active_duration();
        let end = self.delay + active_duration;
        let before = local < self.delay.min(end);
        let after = !before && local >= end;
        let active_time = if before {
            matches!(self.fill, Fill::Backwards | Fill::Both).then_some(0.0)?
        } else if after {
            matches!(self.fill, Fill::Forwards | Fill::Both)
                .then_some((local - self.delay).clamp(0.0, active_duration))?
        } else {
            local - self.delay
        };
        let iterations = self.iterations.max(0.0);
        let overall = if self.duration <= 0.0 {
            if before { 0.0 } else { iterations }
        } else {
            active_time / self.duration
        };
        let mut simple = if overall.is_finite() {
            overall.rem_euclid(1.0)
        } else {
            1.0
        };
        // The end of an iteration reads as 1 of that iteration, not 0 of the next. Inside the
        // active phase the active time is always short of the active duration, so only the
        // after phase can land there.
        let at_end = simple == 0.0 && after && iterations != 0.0 && overall != 0.0;
        if at_end {
            simple = 1.0;
        }
        let iteration = if after && iterations.is_infinite() {
            f64::INFINITY
        } else if at_end {
            (overall.floor() - 1.0).max(0.0)
        } else {
            overall.floor()
        };
        let forwards = match self.direction {
            Direction::Normal => true,
            Direction::Reverse => false,
            Direction::Alternate => is_even(iteration),
            Direction::AlternateReverse => !is_even(iteration),
        };
        let directed = if forwards { simple } else { 1.0 - simple };
        Some(Progress {
            value: self.easing.ease(directed, before),
            iteration,
        })
    }
}

fn is_even(iteration: f64) -> bool {
    !iteration.is_finite() || (iteration / 2.0).fract() == 0.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn at(timing: &Timing, local: f64) -> Option<f64> {
        timing.progress(local).map(|p| p.value)
    }

    #[test]
    fn fill_modes_decide_the_effect_outside_the_active_interval() {
        let mut timing = Timing {
            duration: 1.0,
            delay: 1.0,
            ..Timing::default()
        };
        assert_eq!(at(&timing, 0.5), None);
        assert_eq!(at(&timing, 1.5), Some(0.5));
        assert_eq!(at(&timing, 2.5), None);
        timing.fill = Fill::Backwards;
        assert_eq!(at(&timing, 0.5), Some(0.0));
        timing.fill = Fill::Both;
        assert_eq!(at(&timing, 2.5), Some(1.0));
    }

    #[test]
    fn iterations_directions_and_a_negative_delay() {
        let timing = Timing {
            duration: 1.0,
            delay: -0.25,
            iterations: 3.0,
            direction: Direction::AlternateReverse,
            fill: Fill::Both,
            ..Timing::default()
        };
        assert_eq!(
            at(&timing, 0.0),
            Some(0.75),
            "starts a quarter in, backwards"
        );
        assert_eq!(
            at(&timing, 1.0),
            Some(0.25),
            "the second iteration runs forwards"
        );
        assert_eq!(at(&timing, 10.0), Some(0.0), "ends backwards at the start");
        let infinite = Timing {
            duration: 2.0,
            iterations: f64::INFINITY,
            ..Timing::default()
        };
        assert_eq!(at(&infinite, 1001.0), Some(0.5));
    }

    #[test]
    fn a_zero_duration_jumps_to_its_end() {
        let timing = Timing {
            fill: Fill::Forwards,
            ..Timing::default()
        };
        assert_eq!(at(&timing, 0.0), Some(1.0));
    }

    #[test]
    fn steps_at_their_edges() {
        let steps = |count, position, t, before| Easing::Steps { count, position }.ease(t, before);
        assert_eq!(steps(4, StepPosition::JumpEnd, 0.25, false), 0.25);
        assert_eq!(steps(4, StepPosition::JumpEnd, 0.99, false), 0.75);
        assert_eq!(steps(4, StepPosition::JumpStart, 0.0, false), 0.25);
        assert_eq!(steps(4, StepPosition::JumpStart, 0.0, true), 0.0);
        assert_eq!(steps(2, StepPosition::JumpNone, 0.5, false), 1.0);
        assert_eq!(steps(3, StepPosition::JumpBoth, 0.0, false), 0.25);
        assert_eq!(steps(3, StepPosition::JumpBoth, 1.0, false), 1.0);
    }

    #[test]
    fn named_curves_and_extrapolation() {
        assert!((Easing::EASE_IN.ease(0.5, false) - 0.3153).abs() < 1e-4);
        assert!((Easing::EASE_IN_OUT.ease(0.5, false) - 0.5).abs() < 1e-9);
        let overshoot = Easing::CubicBezier {
            x1: 0.5,
            y1: 1.5,
            x2: 0.5,
            y2: 1.5,
        };
        assert!(overshoot.ease(0.5, false) > 1.0);
        assert_eq!(Easing::EASE_IN.ease(-1.0, false), 0.0, "flat start");
        assert!((Easing::EASE_OUT.ease(-1.0, false) + 1.0 / 0.58).abs() < 1e-9);
    }

    proptest! {
        #[test]
        fn a_bezier_meets_its_ends_and_rises_with_rising_control_points(
            x1 in 0.0f64..=1.0, y1 in 0.0f64..=1.0, x2 in 0.0f64..=1.0, y2 in 0.0f64..=1.0,
            a in 0.0f64..=1.0, b in 0.0f64..=1.0,
        ) {
            let curve = Easing::CubicBezier { x1, y1, x2, y2 };
            prop_assert!(curve.ease(0.0, false).abs() < 1e-6);
            prop_assert!((curve.ease(1.0, false) - 1.0).abs() < 1e-6);
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            prop_assert!(curve.ease(lo, false) <= curve.ease(hi, false) + 1e-6);
        }

        #[test]
        fn progress_stays_in_range_and_is_deterministic(
            duration in 0.0f64..5.0, delay in -5.0f64..5.0, iterations in 0.0f64..4.0,
            local in -10.0f64..20.0,
        ) {
            let timing = Timing {
                duration,
                delay,
                iterations,
                direction: Direction::Alternate,
                fill: Fill::Both,
                ..Timing::default()
            };
            let p = timing.progress(local);
            prop_assert_eq!(p, timing.progress(local));
            if let Some(p) = p {
                prop_assert!((0.0..=1.0).contains(&p.value));
            }
        }
    }
}
