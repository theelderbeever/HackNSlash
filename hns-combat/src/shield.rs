use std::num::NonZeroU16;

use bevy::{ecs::system::SystemParam, prelude::*, reflect::TypePath};
use hns_core::RonAsset;
use serde::Deserialize;
use thiserror::Error;

use crate::{
    Fighter, HalfArc, Length, Move, Weapon, WeaponError,
    weapon::{MoveId, RawMove},
};

/// What a fighter can do with its off hand: block, perhaps parry, and one attack from guard.
#[derive(Asset, TypePath, Debug, Deserialize)]
#[serde(try_from = "RawShield")]
pub struct Shield {
    pub guard: Guard,
    /// `None` for shields too heavy to parry with.
    pub parry: Option<Parry>,
    /// Performed by a light attack while guarding: a short bash, or a long bull rush.
    pub bash: Move,
    /// Whether the bash keeps blocking until its recovery.
    pub braced: bool,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Guard {
    /// Attacks from outside this cone are not blocked.
    pub half_arc: HalfArc,
    /// Stamina lost per point of damage blocked.
    pub cost: Length,
    /// Share of full speed kept while guarding.
    pub speed: Length,
    /// Ticks of stagger when stamina runs out.
    pub break_stagger: u16,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parry {
    /// Ticks after pressing guard in which an attack is parried.
    pub window: NonZeroU16,
    /// Ticks after a press before another can open the window. A successful parry clears it.
    pub cooldown: u16,
    /// Ticks the parried attacker is staggered for.
    pub stagger: u16,
    /// Ticks both fighters freeze for.
    pub hitstop: u16,
}

impl RonAsset for Shield {
    const EXTENSIONS: &'static [&'static str] = &["shield.ron"];
}

#[derive(Debug, Error, PartialEq)]
#[non_exhaustive]
pub enum ShieldError {
    #[error("parry cooldown {cooldown} is shorter than its window {window}")]
    CooldownInsideWindow { cooldown: u16, window: u16 },
    #[error(transparent)]
    Bash(#[from] WeaponError),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawShield {
    guard: Guard,
    #[serde(default)]
    parry: Option<Parry>,
    bash: RawMove,
    #[serde(default)]
    braced: bool,
}

impl TryFrom<RawShield> for Shield {
    type Error = ShieldError;

    fn try_from(raw: RawShield) -> Result<Self, Self::Error> {
        if let Some(Parry {
            window, cooldown, ..
        }) = raw.parry
            && cooldown < window.get()
        {
            return Err(ShieldError::CooldownInsideWindow {
                cooldown,
                window: window.get(),
            });
        }
        Ok(Self {
            guard: raw.guard,
            parry: raw.parry,
            braced: raw.braced,
            // A shield has no other moves for the bash to chain into.
            bash: raw.bash.parse("bash", |name| -> Result<MoveId, _> {
                Err(WeaponError::UnknownMove(name.clone()))
            })?,
        })
    }
}

/// The loaded weapon and shield a fighter is holding.
#[derive(Debug, Clone, Copy)]
pub struct Arms<'a> {
    pub weapon: &'a Weapon,
    pub shield: Option<&'a Shield>,
}

/// Looks up what fighters are holding.
#[derive(SystemParam)]
pub struct Armory<'w> {
    weapons: Res<'w, Assets<Weapon>>,
    shields: Res<'w, Assets<Shield>>,
}

impl Armory<'_> {
    /// `None` until everything the fighter holds has loaded.
    pub fn get(&self, fighter: &Fighter) -> Option<Arms<'_>> {
        let shield = match &fighter.shield {
            Some(shield) => Some(self.shields.get(shield)?),
            None => None,
        };
        Some(Arms {
            weapon: self.weapons.get(&fighter.weapon)?,
            shield,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const PLANK: &str = "(
        guard: (half_arc: 60.0, cost: 2.0, speed: 0.5, break_stagger: 40),
        parry: Some((window: 6, cooldown: 30, stagger: 50, hitstop: 4)),
        bash: (
            startup: 3, active: 2, recovery: 8, dodge_from: 8,
            reach: 1.5, half_arc: 45.0, lunge: 0.0, stamina: 15.0,
            impact: (damage: 2.0, poise: 1.0, hitstop: 2, knockback: 0.0, stagger: 25,
                interrupts: true),
        ),
    )";

    pub(crate) fn plank() -> Shield {
        ron::from_str(PLANK).unwrap()
    }

    #[test]
    fn rejects_a_parry_that_could_be_held_open_by_mashing() {
        let error = ron::from_str::<Shield>(&PLANK.replace("cooldown: 30", "cooldown: 5"));
        assert!(error.unwrap_err().to_string().contains("cooldown"));
    }
}
