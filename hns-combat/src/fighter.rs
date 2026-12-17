use bevy::{prelude::*, reflect::TypePath};
use hns_core::RonAsset;
use serde::Deserialize;
use thiserror::Error;

use crate::{
    ActionState, HalfArc, Intents, Length, Lock, Shield, Weapon, Window,
    intent::CommandBuffer,
    simulation::{Knockback, SIMULATION_HZ},
};

/// Anything that fights. Spawn it with a [`Faction`], [`Position`] and [`Facing`], plus whatever
/// writes its [`Intents`]. It joins combat once its assets have loaded.
#[derive(Component, Debug)]
#[require(
    Intents = Intents::none(),
    ActionState = ActionState::ready(),
    CommandBuffer = CommandBuffer::empty(),
    Lock = Lock::none(),
    Hitstop = Hitstop::none(),
    Knockback = Knockback::none()
)]
pub struct Fighter {
    pub profile: Handle<FighterProfile>,
    pub weapon: Handle<Weapon>,
    pub shield: Option<Handle<Shield>>,
}

/// Fighters of different factions can hit each other.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Faction {
    Heroes,
    Foes,
}

/// How a fighter's body behaves, whatever weapon it holds.
#[derive(Asset, TypePath, Debug, Deserialize)]
#[serde(try_from = "RawProfile")]
pub struct FighterProfile {
    pub health: Length,
    /// Poise damage absorbed before staggering. Raise it for a fighter that is hard to interrupt.
    pub poise: Length,
    /// Ticks without being hit before poise refills.
    pub poise_recovery: u16,
    pub stamina: StaminaProfile,
    /// Radius of the body, in metres.
    pub radius: Length,
    /// Metres per second.
    pub speed: Length,
    /// Degrees per second.
    pub turn_speed: Length,
    /// Ticks an early command stays queued.
    pub buffer: u16,
    pub aim: Aim,
    /// Metres within which an enemy can be locked on to. Going beyond it ends the lock.
    pub lock_range: Length,
    pub dodge: Dodge,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaminaProfile {
    pub max: Length,
    /// Regained per second.
    pub recovery: Length,
    /// Ticks after spending before recovery starts.
    pub delay: u16,
}

/// Attacks turn toward the nearest enemy inside this cone.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Aim {
    pub range: Length,
    pub half_arc: HalfArc,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dodge {
    pub distance: Length,
    pub travel: std::num::NonZeroU16,
    pub recovery: u16,
    pub invulnerable: Window,
}

impl RonAsset for FighterProfile {
    const EXTENSIONS: &'static [&'static str] = &["fighter.ron"];
}

#[derive(Debug, Error, PartialEq)]
#[non_exhaustive]
pub enum ProfileError {
    #[error("{0} must be greater than zero")]
    Zero(&'static str),
    #[error("dodge lasts too many ticks")]
    DodgeTooLong,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProfile {
    health: Length,
    poise: Length,
    poise_recovery: u16,
    stamina: StaminaProfile,
    radius: Length,
    speed: Length,
    turn_speed: Length,
    buffer: u16,
    aim: Aim,
    lock_range: Length,
    dodge: Dodge,
}

impl TryFrom<RawProfile> for FighterProfile {
    type Error = ProfileError;

    fn try_from(raw: RawProfile) -> Result<Self, Self::Error> {
        for (name, value) in [
            ("health", raw.health),
            ("stamina", raw.stamina.max),
            ("radius", raw.radius),
        ] {
            if value.get() == 0.0 {
                return Err(ProfileError::Zero(name));
            }
        }
        if raw.dodge.travel.checked_add(raw.dodge.recovery).is_none() {
            return Err(ProfileError::DodgeTooLong);
        }
        Ok(Self {
            health: raw.health,
            poise: raw.poise,
            poise_recovery: raw.poise_recovery,
            stamina: raw.stamina,
            radius: raw.radius,
            speed: raw.speed,
            turn_speed: raw.turn_speed,
            buffer: raw.buffer,
            aim: raw.aim,
            lock_range: raw.lock_range,
            dodge: raw.dodge,
        })
    }
}

impl Dodge {
    pub fn duration(&self) -> u16 {
        self.travel.get() + self.recovery
    }
}

/// Where a fighter stands on the ground plane, remembering the last tick for smooth rendering.
#[derive(Component, Debug, Clone, Copy)]
pub struct Position {
    previous: Vec2,
    current: Vec2,
}

impl Position {
    pub fn at(position: Vec2) -> Self {
        Self {
            previous: position,
            current: position,
        }
    }

    pub fn get(&self) -> Vec2 {
        self.current
    }

    /// The position `fraction` of the way from the previous tick to the current one.
    pub fn interpolated(&self, fraction: f32) -> Vec2 {
        self.previous.lerp(self.current, fraction)
    }

    pub(crate) fn begin_tick(&mut self) {
        self.previous = self.current;
    }

    pub(crate) fn shift(&mut self, by: Vec2) {
        self.current += by;
    }

    pub(crate) fn confine(&mut self, radius: f32) {
        self.current = self.current.clamp_length_max(radius);
    }
}

/// The way a fighter is looking.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Facing(pub Dir2);

impl Facing {
    pub(crate) fn turn_toward(&mut self, heading: Dir2, max_radians: f32) {
        let angle = self.0.angle_to(*heading);
        self.0 = Rot2::radians(angle.clamp(-max_radians, max_radians)) * self.0;
    }
}

/// Present once a fighter's profile has loaded.
#[derive(Component, Debug, Clone, Copy)]
pub struct Health {
    current: f32,
    max: f32,
}

impl Health {
    pub(crate) fn full(max: Length) -> Self {
        Self {
            current: max.get(),
            max: max.get(),
        }
    }

    pub fn fraction(&self) -> f32 {
        self.current / self.max
    }

    pub fn is_depleted(&self) -> bool {
        self.current <= 0.0
    }

    pub(crate) fn damage(&mut self, amount: Length) {
        self.current = (self.current - amount.get()).max(0.0);
    }
}

/// Resistance to being staggered.
#[derive(Component, Debug, Clone, Copy)]
pub struct Poise {
    damage: f32,
    ticks_since_hit: u16,
}

impl Poise {
    pub(crate) fn full() -> Self {
        Self {
            damage: 0.0,
            ticks_since_hit: 0,
        }
    }

    pub(crate) fn recover(&mut self, delay: u16) {
        self.ticks_since_hit = self.ticks_since_hit.saturating_add(1);
        if self.ticks_since_hit > delay {
            self.damage = 0.0;
        }
    }

    /// Returns whether this broke the fighter's poise, which also refills it.
    pub(crate) fn damage(&mut self, amount: Length, max: Length) -> bool {
        self.ticks_since_hit = 0;
        self.damage += amount.get();
        let broken = self.damage >= max.get();
        if broken {
            self.damage = 0.0;
        }
        broken
    }
}

/// Pays for attacks and blocked hits.
#[derive(Component, Debug, Clone, Copy)]
pub struct Stamina {
    current: f32,
    max: f32,
    ticks_since_spent: u16,
}

impl Stamina {
    pub(crate) fn full(max: Length) -> Self {
        Self {
            current: max.get(),
            max: max.get(),
            ticks_since_spent: 0,
        }
    }

    pub fn fraction(&self) -> f32 {
        self.current / self.max
    }

    pub(crate) fn can_afford(&self, cost: Length) -> bool {
        self.current >= cost.get()
    }

    /// Returns whether this used up the last of it.
    pub(crate) fn spend(&mut self, cost: f32) -> bool {
        if cost > 0.0 {
            self.ticks_since_spent = 0;
        }
        self.current = (self.current - cost).max(0.0);
        self.current == 0.0
    }

    pub(crate) fn recover(&mut self, profile: StaminaProfile) {
        self.ticks_since_spent = self.ticks_since_spent.saturating_add(1);
        if self.ticks_since_spent > profile.delay {
            let gain = profile.recovery.get() / f32::from(SIMULATION_HZ);
            self.current = (self.current + gain).min(self.max);
        }
    }
}

/// Ticks left frozen by an impact.
#[derive(Component, Debug, Clone, Copy)]
pub struct Hitstop(u16);

impl Hitstop {
    pub(crate) fn none() -> Self {
        Self(0)
    }

    pub fn is_frozen(&self) -> bool {
        self.0 > 0
    }

    pub(crate) fn freeze(&mut self, ticks: u16) {
        self.0 = self.0.max(ticks);
    }

    pub(crate) fn thaw(&mut self) {
        self.0 = self.0.saturating_sub(1);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const BRAWLER: &str = "(
        health: 100.0, poise: 20.0, poise_recovery: 60, radius: 0.5,
        stamina: (max: 100.0, recovery: 60.0, delay: 10),
        speed: 6.0, turn_speed: 720.0, buffer: 8,
        aim: (range: 3.0, half_arc: 60.0), lock_range: 10.0,
        dodge: (distance: 3.0, travel: 10, recovery: 5, invulnerable: (1, 8)),
    )";

    pub(crate) fn brawler() -> FighterProfile {
        ron::from_str(BRAWLER).unwrap()
    }

    #[test]
    fn poise_breaks_at_the_threshold_then_refills() {
        let (hit, max) = (Length::try_from(10.0).unwrap(), brawler().poise);
        let mut poise = Poise::full();
        assert!(!poise.damage(hit, max));
        assert!(poise.damage(hit, max));
        assert!(!poise.damage(hit, max));
    }

    #[test]
    fn rejects_zero_health() {
        assert!(ron::from_str::<FighterProfile>(&BRAWLER.replace("100.0", "0.0")).is_err());
    }

    #[test]
    fn turning_is_limited_and_takes_the_short_way() {
        let mut facing = Facing(Dir2::X);
        facing.turn_toward(Dir2::NEG_Y, 0.5);
        assert!((facing.0.to_angle() + 0.5).abs() < 1e-4);
        facing.turn_toward(Dir2::NEG_Y, 10.0);
        assert!(facing.0.dot(Vec2::NEG_Y) > 0.999);
    }
}
