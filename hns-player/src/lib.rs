//! Turns controller and keyboard input into fighter intents, and owns the camera.

mod camera;
mod input;

use bevy::{app::RunFixedMainLoopSystems, input::InputSystems, prelude::*};

pub use camera::{CameraSettings, IsometricCamera};
pub use input::PlayerControlled;

/// Must be added after Bevy's `DefaultPlugins`.
pub struct PlayerPlugin {
    pub camera: CameraSettings,
}

impl Plugin for PlayerPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.camera)
            .insert_resource(input::Device::KeyboardAndMouse)
            .add_systems(Startup, camera::spawn)
            .add_systems(
                PreUpdate,
                input::press_unmapped_triggers.after(InputSystems),
            )
            .add_systems(
                RunFixedMainLoop,
                (
                    (input::detect_device, input::read)
                        .chain()
                        .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
                    camera::follow.in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
                ),
            );
    }
}
