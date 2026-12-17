//! Draws the simulation with placeholder shapes. Reads combat state and never changes it.

mod arena;
mod body;
mod hud;

use bevy::{app::RunFixedMainLoopSystems, prelude::*, ui::UiSystems};

/// Must be added after Bevy's `DefaultPlugins` and the combat plugin.
pub struct PresentationPlugin;

impl Plugin for PresentationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Startup,
            (
                arena::spawn,
                body::load,
                hud::spawn_controls,
                hud::spawn_lock_dot,
            ),
        )
        // After every `Transform` is final for the frame, including the camera's.
        .add_systems(PostUpdate, hud::place_lock_dot.before(UiSystems::Layout))
        .add_systems(
            RunFixedMainLoop,
            (
                (body::dress, hud::add_bars),
                (
                    body::place,
                    body::swing,
                    body::pose_shield,
                    body::flash,
                    body::tint,
                ),
                hud::update_bars,
            )
                .chain()
                .in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
        );
    }
}
