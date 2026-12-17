//! Combat rules shared by every fighter, player or NPC.
//!
//! Controllers write [`Intents`]; everything after that is the same for every fighter. Space is a
//! flat plane: a [`Vec2`](bevy::math::Vec2) holds world `x` and `z`. Durations are counted in
//! simulation ticks at [`SIMULATION_HZ`].

mod action;
mod fighter;
mod intent;
mod lock;
mod quantity;
mod shield;
mod simulation;
mod strike;
mod weapon;

pub use action::{Action, ActionState};
pub use fighter::{
    Aim, Dodge, Facing, Faction, Fighter, FighterProfile, Health, Hitstop, Poise, Position,
    ProfileError, Stamina, StaminaProfile,
};
pub use intent::{Command, Intents};
pub use lock::Lock;
pub use quantity::{HalfArc, Length, QuantityError, Share, Window};
pub use shield::{Armory, Arms, Guard, Parry, Shield, ShieldError};
pub use simulation::{Arena, CombatPlugin, CombatSystems, HitLanded, HitOutcome, SIMULATION_HZ};
pub use strike::Strike;
pub use weapon::{Chain, Impact, Momentum, Move, MoveId, Phase, Weapon, WeaponError};
