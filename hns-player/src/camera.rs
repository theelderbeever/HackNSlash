use bevy::{camera::ScalingMode, prelude::*};
use hns_combat::{HitLanded, Position};

use crate::PlayerControlled;

/// Direction from the ground to the camera: the classic isometric corner view.
const VIEW: Vec3 = Vec3::ONE;
/// Far enough back that nothing in the arena is clipped. Distance does not affect an
/// orthographic view's scale.
const DISTANCE: f32 = 60.0;
/// Shake cycles per second on each axis. Unequal, so the motion does not look like a line.
const SHAKE_FREQUENCY: Vec2 = Vec2::new(27.0, 33.0);

#[derive(Resource, Debug, Clone, Copy)]
pub struct CameraSettings {
    /// Metres of ground visible from the top of the screen to the bottom.
    pub view_height: f32,
    /// How quickly the camera catches up. Higher is tighter.
    pub follow_rate: f32,
    /// Metres of shake per tick of hitstop.
    pub shake: f32,
    /// How quickly shake dies away.
    pub shake_decay: f32,
}

#[derive(Component, Debug)]
pub struct IsometricCamera {
    focus: Vec3,
    shake: f32,
}

/// Converts a screen direction, where `y` points up, to the ground plane.
pub(crate) fn to_ground(screen: Vec2) -> Vec2 {
    let away = -Vec2::new(VIEW.x, VIEW.z).normalize();
    let right = away.perp();
    right * screen.x + away * screen.y
}

/// Where a ray from the camera meets the ground plane.
pub(crate) fn ground_point(ray: Ray3d) -> Option<Vec2> {
    let distance = ray.intersect_plane(Vec3::ZERO, InfinitePlane3d::new(Vec3::Y))?;
    let point = ray.get_point(distance);
    Some(Vec2::new(point.x, point.z))
}

pub(crate) fn spawn(mut commands: Commands, settings: Res<CameraSettings>) {
    commands.spawn((
        Camera3d::default(),
        Projection::from(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: settings.view_height,
            },
            ..OrthographicProjection::default_3d()
        }),
        placement(Vec3::ZERO),
        IsometricCamera {
            focus: Vec3::ZERO,
            shake: 0.0,
        },
    ));
}

fn placement(focus: Vec3) -> Transform {
    Transform::from_translation(focus + VIEW.normalize() * DISTANCE).looking_at(focus, Vec3::Y)
}

pub(crate) fn follow(
    time: Res<Time<Real>>,
    fixed: Res<Time<Fixed>>,
    settings: Res<CameraSettings>,
    mut hits: MessageReader<HitLanded>,
    players: Query<&Position, With<PlayerControlled>>,
    mut cameras: Query<(&mut IsometricCamera, &mut Transform)>,
) {
    let strongest = hits.read().map(|hit| hit.impact.hitstop).max().unwrap_or(0);
    let delta = time.delta_secs();
    for (mut camera, mut transform) in &mut cameras {
        if let Some(player) = players.iter().next() {
            let ground = player.interpolated(fixed.overstep_fraction());
            let target = Vec3::new(ground.x, 0.0, ground.y);
            camera
                .focus
                .smooth_nudge(&target, settings.follow_rate, delta);
        }
        camera.shake = (camera.shake * (-settings.shake_decay * delta).exp())
            .max(f32::from(strongest) * settings.shake);

        *transform = placement(camera.focus);
        let wave = (SHAKE_FREQUENCY * time.elapsed_secs_wrapped() * std::f32::consts::TAU)
            .map(f32::sin)
            * camera.shake;
        let shake = transform.right() * wave.x + transform.up() * wave.y;
        transform.translation += shake;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_directions_match_what_the_camera_shows() {
        let camera = placement(Vec3::ZERO);
        let ground = |screen| {
            let ground = to_ground(screen);
            Vec3::new(ground.x, 0.0, ground.y)
        };
        assert!(ground(Vec2::X).dot(*camera.right()) > 0.999);
        assert!(ground(Vec2::Y).dot(*camera.forward()) > 0.5);
        assert!(ground(Vec2::Y).dot(*camera.right()).abs() < 1e-5);
    }

    #[test]
    fn the_middle_of_the_screen_points_at_the_camera_focus() {
        let camera = placement(Vec3::new(3.0, 0.0, -2.0));
        let ray = Ray3d::new(camera.translation, camera.forward());
        let point = ground_point(ray).unwrap();
        assert!(point.distance(Vec2::new(3.0, -2.0)) < 1e-3, "{point}");
    }
}
