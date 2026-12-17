use bevy::prelude::*;
use hns_combat::Arena;

pub(crate) fn spawn(
    mut commands: Commands,
    arena: Res<Arena>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.spawn((
        Mesh3d(meshes.add(Cylinder::new(arena.radius, 0.2).mesh().resolution(96))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(0.23, 0.25, 0.29),
            perceptual_roughness: 0.95,
            ..default()
        })),
        Transform::from_xyz(0.0, -0.1, 0.0),
    ));

    // Marks on the floor make movement readable on an otherwise blank surface.
    let mark = meshes.add(Cuboid::new(0.12, 0.02, 0.12));
    let paint = materials.add(Color::srgb(0.36, 0.39, 0.45));
    let extent = arena.radius as i32;
    for x in (-extent..=extent).step_by(2) {
        for z in (-extent..=extent).step_by(2) {
            let at = Vec3::new(x as f32, 0.0, z as f32);
            if at.length() < arena.radius {
                commands.spawn((
                    Mesh3d(mark.clone()),
                    MeshMaterial3d(paint.clone()),
                    Transform::from_translation(at),
                ));
            }
        }
    }

    commands.spawn((
        DirectionalLight {
            illuminance: 9_000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::default().looking_to(Vec3::new(-0.4, -1.0, -0.9), Vec3::Y),
    ));
}
