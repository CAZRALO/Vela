//! Analytical mass-1 springs ported from Smooth (`crates/motion/src/lib.rs`).
//! Supports velocity-preserving interruption so rapid hover/open/close changes never jump.
use std::time::{Duration, Instant};

/// A mass-1 damped spring. `omega` is angular frequency (rad/s), `zeta` is damping ratio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub omega: f32,
    pub zeta: f32,
}

impl Spring {
    pub const fn new(omega: f32, zeta: f32) -> Self {
        Self { omega, zeta }
    }

    /// Position and velocity `t` seconds after starting at `(x0, v0)` toward `target`.
    pub fn sample(&self, x0: f32, v0: f32, target: f32, t: f32) -> (f32, f32) {
        let (w, z, d) = (self.omega, self.zeta, x0 - target);
        if t <= 0.0 {
            return (x0, v0);
        }
        if (z - 1.0).abs() < 1e-3 {
            let c = v0 + w * d;
            let e = (-w * t).exp();
            return (target + (d + c * t) * e, (c - w * (d + c * t)) * e);
        }
        if z < 1.0 {
            let wd = w * (1.0 - z * z).sqrt();
            let e = (-z * w * t).exp();
            let b = (v0 + z * w * d) / wd;
            let (s, c) = (wd * t).sin_cos();
            let x = e * (d * c + b * s);
            let v = -z * w * x + e * wd * (b * c - d * s);
            return (target + x, v);
        }
        let q = w * (z * z - 1.0).sqrt();
        let (r1, r2) = (-z * w + q, -z * w - q);
        let c2 = (v0 - r1 * d) / (r2 - r1);
        let c1 = d - c2;
        let (e1, e2) = ((r1 * t).exp(), (r2 * t).exp());
        (target + c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
    }

    /// Time until envelope decays within `eps` of travelled distance.
    pub fn settle(&self, eps: f32) -> f32 {
        let decay = if self.zeta <= 1.0 {
            self.zeta * self.omega
        } else {
            self.omega * (self.zeta - (self.zeta * self.zeta - 1.0).sqrt())
        };
        -eps.ln() / decay.max(1e-4)
    }
}

/// Smooth motion tokens (exact values from Smooth `crates/motion/src/lib.rs`).
pub mod tokens {
    use super::Spring;

    /// Opening panels, islands expanding.
    pub const PANEL: Spring = Spring::new(15.0, 0.78);
    /// Closing/collapsing — critically damped so exit never overshoots.
    pub const RETREAT: Spring = Spring::new(19.0, 1.0);
    /// Hover highlight glides, lens magnification following pointer.
    pub const FOLLOW: Spring = Spring::new(22.0, 0.82);
    /// Small release bounce / icon click feedback.
    pub const BOUNCE: Spring = Spring::new(25.0, 0.42);
    /// Instant press-down squash feedback.
    pub const FEEDBACK: Spring = Spring::new(32.0, 1.0);
}

/// A scalar value animated by a `Spring`, preserving position & velocity on retarget.
#[derive(Clone, Copy, Debug)]
pub struct Animated {
    spring: Spring,
    from: f32,
    velocity: f32,
    target: f32,
    start: Instant,
    instant: bool,
}

impl Animated {
    pub fn new(value: f32) -> Self {
        Self {
            spring: tokens::FOLLOW,
            from: value,
            velocity: 0.0,
            target: value,
            start: Instant::now(),
            instant: true,
        }
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn at(&self, now: Instant) -> (f32, f32) {
        if self.instant {
            return (self.target, 0.0);
        }
        let t = now.saturating_duration_since(self.start).as_secs_f32();
        if t > self.spring.settle(0.0008) {
            return (self.target, 0.0);
        }
        self.spring.sample(self.from, self.velocity, self.target, t)
    }

    pub fn value(&self, now: Instant) -> f32 {
        self.at(now).0
    }

    pub fn settled(&self, now: Instant) -> bool {
        if self.instant {
            return true;
        }
        let t = now.saturating_duration_since(self.start).as_secs_f32();
        if t > self.spring.settle(0.0008) {
            return true;
        }
        let (x, v) = self.spring.sample(self.from, self.velocity, self.target, t);
        (x - self.target).abs() < 0.0015 && v.abs() < 0.015
    }

    pub fn set(&mut self, value: f32) {
        self.from = value;
        self.target = value;
        self.velocity = 0.0;
        self.instant = true;
    }

    /// Retarget toward `target` with `spring`, preserving live position & velocity.
    /// Returns `true` if a new animation was started (not already settled at target).
    pub fn go(&mut self, now: Instant, target: f32, spring: Spring) -> bool {
        let (x, v) = self.at(now);
        if (self.target - target).abs() < 1e-4 && (x - target).abs() < 1e-3 && v.abs() < 1e-2 {
            return false;
        }
        if (x - target).abs() < 1e-4 && v.abs() < 1e-3 {
            self.set(target);
            return false;
        }
        self.spring = spring;
        self.from = x;
        self.velocity = v;
        self.target = target;
        self.start = now;
        self.instant = false;
        true
    }

    /// Snap cleanly once settled so future reads take the fast path.
    pub fn finalize_if_settled(&mut self, now: Instant) -> bool {
        if !self.instant && self.settled(now) {
            let t = self.target;
            self.set(t);
            return true;
        }
        false
    }

    #[allow(dead_code)]
    pub fn remaining(&self, now: Instant) -> Duration {
        if self.settled(now) {
            return Duration::ZERO;
        }
        let gone = now.saturating_duration_since(self.start).as_secs_f32();
        Duration::from_secs_f32((self.spring.settle(0.0008) - gone).max(0.0))
    }
}
