use std::num::NonZeroU16;

use bevy::{prelude::*, reflect::TypePath};
use hns_combat::{Command, Length};
use hns_core::RonAsset;
use serde::Deserialize;
use thiserror::Error;

/// How an NPC fights.
///
/// ```
/// use hns_ai::Temperament;
///
/// let text = "(
///     engage_range: 2.5,
///     rest: 45,
///     circle_speed: 0.4,
///     patterns: [[Light, Light, Heavy], [Heavy]],
/// )";
/// assert!(ron::from_str::<Temperament>(text).is_ok());
/// assert!(ron::from_str::<Temperament>(&text.replace("[Heavy]", "[]")).is_err());
/// ```
#[derive(Asset, TypePath, Debug, Deserialize)]
#[serde(try_from = "RawTemperament")]
pub struct Temperament {
    pub(crate) engage_range: Length,
    pub(crate) rest: u16,
    pub(crate) circle_speed: Length,
    patterns: Vec<Vec<Command>>,
    pub(crate) evasion: Option<Evasion>,
}

impl RonAsset for Temperament {
    const EXTENSIONS: &'static [&'static str] = &["brain.ron"];
}

impl Temperament {
    /// Patterns are used in turn, so a player can learn the order.
    pub(crate) fn pattern(&self, index: usize) -> &[Command] {
        &self.patterns[index % self.patterns.len()]
    }
}

/// Dodges one in `every` attacks begun within `range`.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evasion {
    pub every: NonZeroU16,
    pub range: Length,
}

#[derive(Debug, Error, PartialEq)]
#[non_exhaustive]
pub enum BrainError {
    #[error("at least one attack pattern is required")]
    NoPatterns,
    #[error("attack pattern {0} is empty")]
    EmptyPattern(usize),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTemperament {
    /// Distance at which an attack pattern can start.
    engage_range: Length,
    /// Ticks between attack patterns.
    rest: u16,
    /// Share of full speed used to circle while resting.
    circle_speed: Length,
    patterns: Vec<Vec<Command>>,
    #[serde(default)]
    evasion: Option<Evasion>,
}

impl TryFrom<RawTemperament> for Temperament {
    type Error = BrainError;

    fn try_from(raw: RawTemperament) -> Result<Self, Self::Error> {
        if raw.patterns.is_empty() {
            return Err(BrainError::NoPatterns);
        }
        if let Some(index) = raw.patterns.iter().position(Vec::is_empty) {
            return Err(BrainError::EmptyPattern(index));
        }
        Ok(Self {
            engage_range: raw.engage_range,
            rest: raw.rest,
            circle_speed: raw.circle_speed,
            patterns: raw.patterns,
            evasion: raw.evasion,
        })
    }
}

/// Puts a fighter under AI control.
#[derive(Component, Debug)]
pub struct Brain {
    pub(crate) temperament: Handle<Temperament>,
    pub(crate) pattern: usize,
    pub(crate) rest: u16,
    pub(crate) combo: Option<Combo>,
    pub(crate) threats: u16,
    pub(crate) last_threat: Option<(Entity, u32)>,
}

/// Progress through an attack pattern.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Combo {
    pub(crate) step: usize,
    /// The action serial when `step` was requested. A new serial means it was acted on.
    pub(crate) serial: u32,
}

impl Brain {
    pub fn new(temperament: Handle<Temperament>) -> Self {
        Self {
            temperament,
            pattern: 0,
            rest: 0,
            combo: None,
            threats: 0,
            last_threat: None,
        }
    }

    /// Counts an attack the first time it is seen and returns whether to dodge it.
    pub(crate) fn should_evade(
        &mut self,
        evasion: Evasion,
        attacker: Entity,
        serial: u32,
        distance: f32,
    ) -> bool {
        if distance > evasion.range.get() || self.last_threat == Some((attacker, serial)) {
            return false;
        }
        self.last_threat = Some((attacker, serial));
        self.threats = (self.threats + 1) % evasion.every;
        self.threats == 0
    }

    pub(crate) fn finish_combo(&mut self, rest: u16) {
        self.combo = None;
        self.pattern = self.pattern.wrapping_add(1);
        self.rest = rest;
    }
}
