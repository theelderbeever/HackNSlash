//! Decides what NPCs want to do and writes it as [`Intents`](hns_combat::Intents), the same way player input does.

mod brain;
mod decide;

use bevy::prelude::*;
use hns_core::RonAssetPlugin;

pub use brain::{Brain, BrainError, Evasion, Temperament};

/// Runs every [`Brain`] once per simulation tick, before combat. Must be added after Bevy's
/// `AssetPlugin`.
pub struct AiPlugin;

impl Plugin for AiPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(RonAssetPlugin::<Temperament>::new())
            .add_systems(FixedPreUpdate, decide::decide);
    }
}
