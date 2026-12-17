use bevy::prelude::*;
use hns_combat::{
    Action, ActionState, Facing, Faction, Fighter, FighterProfile, Health, HitLanded, Phase,
    Position, Weapon,
};

pub(crate) const BODY_HEIGHT: f32 = 1.8;
const WEAPON_HEIGHT: f32 = 1.0;
/// Where the weapon rests, as an angle from straight ahead.
const REST_ANGLE: f32 = -0.9;
const FLASH_SECONDS: f32 = 0.1;

const STAGGERED: Color = Color::srgb(0.95, 0.8, 0.2);
const INVULNERABLE: Color = Color::srgb(0.6, 0.9, 1.0);
const DEAD: Color = Color::srgb(0.2, 0.2, 0.22);

/// The child that swings around the body.
#[derive(Component)]
pub(crate) struct WeaponPivot;

/// Seconds left of the white flash from being hit.
#[derive(Component)]
pub(crate) struct Flash(f32);

#[derive(Resource)]
pub(crate) struct Shapes {
    nose: Handle<Mesh>,
    blade: Handle<Mesh>,
    dark: Handle<StandardMaterial>,
    steel: Handle<StandardMaterial>,
}

struct Palette {
    base: Color,
    telegraph: Color,
}

impl Palette {
    fn of(faction: Faction) -> Self {
        match faction {
            Faction::Heroes => Self {
                base: Color::srgb(0.2, 0.5, 0.9),
                telegraph: Color::srgb(0.35, 0.65, 1.0),
            },
            Faction::Foes => Self {
                base: Color::srgb(0.5, 0.3, 0.5),
                telegraph: Color::srgb(1.0, 0.12, 0.08),
            },
        }
    }
}

pub(crate) fn load(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.insert_resource(Shapes {
        nose: meshes.add(Cuboid::new(0.2, 0.2, 0.35)),
        blade: meshes.add(Cuboid::new(0.12, 0.12, 1.0)),
        dark: materials.add(Color::srgb(0.08, 0.08, 0.1)),
        steel: materials.add(Color::srgb(0.85, 0.87, 0.9)),
    });
}

/// Gives newly admitted fighters a body.
pub(crate) fn dress(
    mut commands: Commands,
    shapes: Res<Shapes>,
    profiles: Res<Assets<FighterProfile>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    fighters: Query<(Entity, &Fighter, &Faction), Added<Health>>,
) {
    for (entity, fighter, faction) in &fighters {
        let Some(profile) = profiles.get(&fighter.profile) else {
            continue;
        };
        let radius = profile.radius.get();
        let shaft = (BODY_HEIGHT - 2.0 * radius).max(0.0);
        commands.entity(entity).insert((
            Mesh3d(meshes.add(Capsule3d::new(radius, shaft))),
            MeshMaterial3d(materials.add(Palette::of(*faction).base)),
            Transform::default(),
            Flash(0.0),
            children![
                (
                    Mesh3d(shapes.nose.clone()),
                    MeshMaterial3d(shapes.dark.clone()),
                    Transform::from_xyz(0.0, 0.45, -radius),
                ),
                (
                    WeaponPivot,
                    Transform::from_xyz(0.0, WEAPON_HEIGHT - BODY_HEIGHT / 2.0, 0.0),
                    Visibility::default(),
                    children![(
                        Mesh3d(shapes.blade.clone()),
                        MeshMaterial3d(shapes.steel.clone()),
                        // Starts at the body's surface, with its length along the pivot's forward.
                        Transform::from_xyz(0.0, 0.0, -0.5),
                    )],
                ),
            ],
        ));
    }
}

pub(crate) fn place(
    fixed: Res<Time<Fixed>>,
    mut fighters: Query<(&Position, &Facing, &ActionState, &mut Transform), With<Fighter>>,
) {
    for (position, facing, state, mut transform) in &mut fighters {
        let ground = position.interpolated(fixed.overstep_fraction());
        let upright = Transform::from_xyz(ground.x, BODY_HEIGHT / 2.0, ground.y)
            .looking_to(Vec3::new(facing.0.x, 0.0, facing.0.y), Vec3::Y);
        *transform = match state.action() {
            Action::Stagger { .. } => {
                upright * Transform::from_rotation(Quat::from_rotation_x(0.3))
            }
            Action::Dodge { .. } => upright.with_scale(Vec3::new(1.0, 0.7, 1.0)),
            Action::Dead => {
                let mut fallen = upright
                    * Transform::from_rotation(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2));
                fallen.translation.y = 0.5;
                fallen
            }
            Action::Ready | Action::Attack { .. } => upright,
        };
    }
}

/// Poses the weapon from the attack's phase: wind up, sweep the arc, return to rest.
pub(crate) fn swing(
    weapons: Res<Assets<Weapon>>,
    fighters: Query<(&Fighter, &ActionState, &Children)>,
    mut pivots: Query<&mut Transform, With<WeaponPivot>>,
) {
    for (fighter, state, children) in &fighters {
        let Some(weapon) = weapons.get(&fighter.weapon) else {
            continue;
        };
        let (angle, length) = match state.attack(weapon) {
            Some((attack, phase)) => {
                let arc = attack.half_arc.radians();
                let angle = match phase {
                    Phase::Startup(progress) => REST_ANGLE.lerp(-arc, progress),
                    Phase::Active(progress) => (-arc).lerp(arc, progress),
                    Phase::Recovery(progress) => arc.lerp(REST_ANGLE, progress * progress),
                };
                (angle, attack.reach.get())
            }
            None => (REST_ANGLE, 1.2),
        };
        for child in children {
            if let Ok(mut pivot) = pivots.get_mut(*child) {
                pivot.rotation = Quat::from_rotation_y(angle);
                pivot.scale.z = length;
            }
        }
    }
}

pub(crate) fn flash(
    time: Res<Time>,
    mut hits: MessageReader<HitLanded>,
    mut flashes: Query<&mut Flash>,
) {
    for mut flash in &mut flashes {
        flash.0 = (flash.0 - time.delta_secs()).max(0.0);
    }
    for hit in hits.read() {
        if let Ok(mut flash) = flashes.get_mut(hit.target) {
            flash.0 = FLASH_SECONDS;
        }
    }
}

pub(crate) fn tint(
    weapons: Res<Assets<Weapon>>,
    profiles: Res<Assets<FighterProfile>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    fighters: Query<(
        &Fighter,
        &Faction,
        &ActionState,
        &Flash,
        &MeshMaterial3d<StandardMaterial>,
    )>,
) {
    for (fighter, faction, state, flash, material) in &fighters {
        let (Some(weapon), Some(profile)) =
            (weapons.get(&fighter.weapon), profiles.get(&fighter.profile))
        else {
            continue;
        };
        let palette = Palette::of(*faction);
        let color = if flash.0 > 0.0 {
            Color::WHITE
        } else {
            match state.action() {
                Action::Dead => DEAD,
                Action::Stagger { .. } => STAGGERED,
                Action::Dodge { .. } if state.is_invulnerable(profile) => INVULNERABLE,
                _ => match state.attack(weapon) {
                    Some((_, Phase::Startup(_) | Phase::Active(_))) => palette.telegraph,
                    _ => palette.base,
                },
            }
        };
        // Mutable access re-uploads the material, so only take it on a change.
        if materials
            .get(material)
            .is_some_and(|current| current.base_color != color)
            && let Some(mut current) = materials.get_mut(material)
        {
            current.base_color = color;
        }
    }
}
