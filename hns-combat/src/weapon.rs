use std::{collections::BTreeMap, num::NonZeroU16};

use bevy::{prelude::*, reflect::TypePath};
use hns_core::RonAsset;
use serde::Deserialize;
use thiserror::Error;

use crate::{Command, HalfArc, Length, Share, Window};

/// Index of a move within the [`Weapon`] that issued it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoveId(usize);

/// A complete moveset. Follow-ups are written by name and resolved on load, so a loaded weapon
/// never refers to a move it does not have.
///
/// ```
/// use hns_combat::{Command, Weapon};
///
/// let weapon: Weapon = ron::from_str(r#"(
///     light: "jab",
///     heavy: "jab",
///     moves: {
///         "jab": (
///             startup: 4, active: 2, recovery: 10, dodge_from: 8,
///             reach: 1.5, half_arc: 45.0, lunge: 0.2, stamina: 5.0,
///             impact: (damage: 5.0, poise: 5.0, hitstop: 3, knockback: 0.5, stagger: 12),
///         ),
///     },
/// )"#).unwrap();
///
/// assert!(weapon.opener(Command::Light).is_some());
/// assert!(weapon.opener(Command::Dodge).is_none());
/// ```
#[derive(Asset, TypePath, Debug, Deserialize)]
#[serde(try_from = "RawWeapon")]
pub struct Weapon {
    moves: Vec<Move>,
    light: MoveId,
    heavy: MoveId,
}

impl RonAsset for Weapon {
    const EXTENSIONS: &'static [&'static str] = &["weapon.ron"];
}

impl Weapon {
    /// The move that starts a combo.
    pub fn opener(&self, command: Command) -> Option<MoveId> {
        match command {
            Command::Light => Some(self.light),
            Command::Heavy => Some(self.heavy),
            Command::Dodge => None,
        }
    }

    /// `None` only when a hot reload removed the move while it was in use.
    pub fn get(&self, id: MoveId) -> Option<&Move> {
        self.moves.get(id.0)
    }
}

/// One attack: how long each phase lasts, what it can cancel into and what it does on hit.
#[derive(Debug, Clone)]
pub struct Move {
    pub startup: u16,
    pub active: NonZeroU16,
    pub recovery: u16,
    /// First tick that can be cancelled into a dodge or a guard.
    pub dodge_from: u16,
    pub chain: Option<Chain>,
    pub reach: Length,
    pub half_arc: HalfArc,
    /// First tick of the step forward, which lasts until active ends.
    pub lunge_from: u16,
    /// Distance stepped forward.
    pub lunge: Length,
    /// Stamina needed to start the move, and spent by it.
    pub stamina: Length,
    pub impact: Impact,
    /// Present on charges.
    pub momentum: Option<Momentum>,
}

/// When a move can cancel into the next one, and which.
#[derive(Debug, Clone)]
pub struct Chain {
    pub window: Window,
    pub light: Option<MoveId>,
    pub heavy: Option<MoveId>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Impact {
    pub damage: Length,
    pub poise: Length,
    /// Ticks both fighters freeze for.
    pub hitstop: u16,
    pub knockback: Length,
    pub stagger: u16,
    /// Staggers a target that is still winding up an attack, whatever its poise.
    #[serde(default)]
    pub interrupts: bool,
}

/// Makes a move pick up speed over its lunge and hit harder the further it has travelled. It stops
/// at the first thing it hits. The move's [`Impact`] is what it delivers at full power.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Momentum {
    /// Share of the impact delivered without travelling at all.
    pub floor: Share,
    /// Metres travelled to reach full power.
    pub full_at: Length,
    /// Metres travelled before the move can interrupt.
    pub interrupt_from: Length,
}

impl Impact {
    fn scaled(self, share: Share) -> Self {
        let ticks = |ticks: u16| (f32::from(ticks) * share.get()).round() as u16;
        Self {
            damage: self.damage.scaled(share),
            poise: self.poise.scaled(share),
            hitstop: ticks(self.hitstop),
            knockback: self.knockback.scaled(share),
            stagger: ticks(self.stagger),
            interrupts: self.interrupts,
        }
    }
}

/// Where in a move a tick falls, with progress through that phase from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    Startup(f32),
    Active(f32),
    Recovery(f32),
}

impl Move {
    pub fn duration(&self) -> u16 {
        self.startup + self.active.get() + self.recovery
    }

    pub fn phase(&self, tick: u16) -> Phase {
        let progress = |since: u16, length: u16| f32::from(tick - since) / f32::from(length.max(1));
        let recovery_from = self.startup + self.active.get();
        if tick < self.startup {
            Phase::Startup(progress(0, self.startup))
        } else if tick < recovery_from {
            Phase::Active(progress(self.startup, self.active.get()))
        } else {
            Phase::Recovery(progress(recovery_from, self.recovery).min(1.0))
        }
    }

    /// What the move does to a target after covering `travelled` metres.
    pub(crate) fn impact_after(&self, travelled: f32) -> Impact {
        let Some(momentum) = self.momentum else {
            return self.impact;
        };
        let covered = Share::of(travelled, momentum.full_at);
        Impact {
            interrupts: self.impact.interrupts && travelled >= momentum.interrupt_from.get(),
            ..self.impact.scaled(momentum.floor.rising(covered))
        }
    }

    /// Distance stepped forward on `tick`.
    pub(crate) fn step(&self, tick: u16) -> f32 {
        let until = self.startup + self.active.get();
        if (self.lunge_from..until).contains(&tick) {
            let ticks = f32::from(until - self.lunge_from);
            let gone = f32::from(tick - self.lunge_from);
            let share = if self.momentum.is_some() {
                // Constant acceleration from standing.
                (2.0 * gone + 1.0) / (ticks * ticks)
            } else {
                ticks.recip()
            };
            self.lunge.get() * share
        } else {
            0.0
        }
    }

    /// The follow-up for `command`, if this tick allows it.
    pub fn follow_up(&self, command: Command, tick: u16) -> Option<MoveId> {
        let chain = self.chain.as_ref()?;
        if !chain.window.contains(tick) {
            return None;
        }
        match command {
            Command::Light => chain.light,
            Command::Heavy => chain.heavy,
            Command::Dodge => None,
        }
    }
}

#[derive(Debug, Error, PartialEq)]
#[non_exhaustive]
pub enum WeaponError {
    #[error("no move is named `{0}`")]
    UnknownMove(String),
    #[error("move `{0}` lasts too many ticks")]
    TooLong(String),
    #[error("move `{0}` starts its lunge after it stops being active")]
    LateLunge(String),
    #[error("move `{name}` lasts {duration} ticks but refers to tick {tick}")]
    PastEnd {
        name: String,
        duration: u16,
        tick: u16,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWeapon {
    light: String,
    heavy: String,
    moves: BTreeMap<String, RawMove>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawMove {
    startup: u16,
    active: NonZeroU16,
    recovery: u16,
    dodge_from: u16,
    #[serde(default)]
    chain: Option<RawChain>,
    reach: Length,
    half_arc: HalfArc,
    #[serde(default)]
    lunge_from: u16,
    lunge: Length,
    stamina: Length,
    impact: Impact,
    #[serde(default)]
    momentum: Option<Momentum>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawChain {
    window: Window,
    #[serde(default)]
    light: Option<String>,
    #[serde(default)]
    heavy: Option<String>,
}

impl TryFrom<RawWeapon> for Weapon {
    type Error = WeaponError;

    fn try_from(raw: RawWeapon) -> Result<Self, Self::Error> {
        let names: Vec<&str> = raw.moves.keys().map(String::as_str).collect();
        let resolve = |name: &String| {
            names
                .binary_search(&name.as_str())
                .map(MoveId)
                .map_err(|_| WeaponError::UnknownMove(name.clone()))
        };
        let moves = raw
            .moves
            .iter()
            .map(|(name, raw)| raw.parse(name, resolve))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            moves,
            light: resolve(&raw.light)?,
            heavy: resolve(&raw.heavy)?,
        })
    }
}

impl RawMove {
    pub(crate) fn parse(
        &self,
        name: &str,
        resolve: impl Fn(&String) -> Result<MoveId, WeaponError>,
    ) -> Result<Move, WeaponError> {
        let duration = self
            .startup
            .checked_add(self.active.get())
            .and_then(|ticks| ticks.checked_add(self.recovery))
            .ok_or_else(|| WeaponError::TooLong(name.to_owned()))?;
        if self.lunge_from >= self.startup + self.active.get() {
            return Err(WeaponError::LateLunge(name.to_owned()));
        }
        let within = |tick: u16| {
            if tick <= duration {
                Ok(tick)
            } else {
                Err(WeaponError::PastEnd {
                    name: name.to_owned(),
                    duration,
                    tick,
                })
            }
        };
        let chain = self
            .chain
            .as_ref()
            .map(|chain| {
                within(chain.window.until())?;
                Ok(Chain {
                    window: chain.window,
                    light: chain.light.as_ref().map(&resolve).transpose()?,
                    heavy: chain.heavy.as_ref().map(&resolve).transpose()?,
                })
            })
            .transpose()?;
        Ok(Move {
            startup: self.startup,
            active: self.active,
            recovery: self.recovery,
            dodge_from: within(self.dodge_from)?,
            chain,
            reach: self.reach,
            half_arc: self.half_arc,
            lunge_from: self.lunge_from,
            lunge: self.lunge,
            stamina: self.stamina,
            impact: self.impact,
            momentum: self.momentum,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// `jab` chains into `cross` on ticks 6..12 and can be dodged out of from tick 9.
    pub(crate) const FISTS: &str = r#"(
        light: "jab",
        heavy: "cross",
        moves: {
            "jab": (
                startup: 4, active: 2, recovery: 8, dodge_from: 9,
                chain: Some((window: (6, 12), light: Some("cross"))),
                reach: 1.5, half_arc: 45.0, lunge: 0.0, stamina: 10.0,
                impact: (damage: 10.0, poise: 10.0, hitstop: 3, knockback: 1.0, stagger: 20),
            ),
            "cross": (
                startup: 6, active: 2, recovery: 12, dodge_from: 14,
                reach: 1.5, half_arc: 45.0, lunge: 0.0, stamina: 10.0,
                impact: (damage: 25.0, poise: 30.0, hitstop: 6, knockback: 2.0, stagger: 30),
            ),
        },
    )"#;

    pub(crate) fn fists() -> Weapon {
        ron::from_str(FISTS).unwrap()
    }

    #[test]
    fn phases_cover_the_whole_move() {
        let weapon = fists();
        let jab = weapon.get(weapon.light).unwrap();
        assert!(matches!(jab.phase(3), Phase::Startup(_)));
        assert!(matches!(jab.phase(4), Phase::Active(_)));
        assert!(matches!(jab.phase(5), Phase::Active(_)));
        assert!(matches!(jab.phase(6), Phase::Recovery(_)));
        assert_eq!(jab.duration(), 14);
    }

    #[test]
    fn lunge_covers_its_distance_once_it_starts() {
        let weapon: Weapon =
            ron::from_str(&FISTS.replacen("lunge: 0.0", "lunge_from: 4, lunge: 3.0", 1)).unwrap();
        let jab = weapon.get(weapon.light).unwrap();
        let steps: Vec<f32> = (0..jab.duration()).map(|tick| jab.step(tick)).collect();
        assert_eq!(steps[3], 0.0);
        assert!((steps.iter().sum::<f32>() - 3.0).abs() < 1e-5);
        let late = FISTS.replacen("lunge: 0.0", "lunge_from: 6, lunge: 3.0", 1);
        assert!(ron::from_str::<Weapon>(&late).is_err());
    }

    #[test]
    fn rejects_unknown_follow_up() {
        let error = ron::from_str::<Weapon>(
            &FISTS.replace(r#"light: Some("cross")"#, r#"light: Some("uppercut")"#),
        )
        .unwrap_err();
        assert!(error.to_string().contains("uppercut"), "{error}");
    }

    #[test]
    fn rejects_window_past_the_end_of_the_move() {
        let error = ron::from_str::<Weapon>(&FISTS.replace("(6, 12)", "(6, 99)")).unwrap_err();
        assert!(error.to_string().contains("99"), "{error}");
    }
}
