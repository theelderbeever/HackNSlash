use bevy::prelude::*;
use hns_combat::{
    Action, ActionState, Armory, Facing, Faction, Fighter, FighterProfile, Health, HitLanded,
    HitOutcome, Phase, Position,
};

pub(crate) const BODY_HEIGHT: f32 = 1.8;
const WEAPON_HEIGHT: f32 = 1.0;
/// Where the weapon rests, as an angle from straight ahead.
const REST_ANGLE: f32 = -0.9;
const FLASH_SECONDS: f32 = 0.1;

/// Where the shield hangs, as an angle from straight ahead.
const SHIELD_REST_ANGLE: f32 = 1.4;
/// Guard angle at which the placeholder shield is drawn at its normal width. Wider guards get a
/// wider shield, so they can be told apart.
const SHIELD_HALF_ARC: f32 = std::f32::consts::FRAC_PI_3;
/// Metres the shield is pushed out by a bash.
const BASH_THRUST: f32 = 0.6;

const STAGGERED: Color = Color::srgb(0.95, 0.8, 0.2);
const INVULNERABLE: Color = Color::srgb(0.6, 0.9, 1.0);
const DEAD: Color = Color::srgb(0.2, 0.2, 0.22);

/// The child that swings around the body.
#[derive(Component)]
pub(crate) struct WeaponPivot;

/// The child that carries the shield around the body.
#[derive(Component)]
pub(crate) struct ShieldPivot;

/// A brief colour showing how the last hit went.
#[derive(Component)]
pub(crate) struct Flash {
    seconds: f32,
    color: Color,
}

impl Flash {
    fn color_of(outcome: HitOutcome) -> Color {
        match outcome {
            HitOutcome::Struck { .. } => Color::WHITE,
            HitOutcome::Blocked => Color::srgb(0.45, 0.55, 0.75),
            HitOutcome::GuardBroken => Color::srgb(1.0, 0.45, 0.05),
            HitOutcome::Parried => Color::srgb(0.3, 1.0, 0.4),
        }
    }
}

#[derive(Resource)]
pub(crate) struct Shapes {
    nose: Handle<Mesh>,
    blade: Handle<Mesh>,
    shield: Handle<Mesh>,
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
        shield: meshes.add(Cuboid::new(0.6, 0.7, 0.08)),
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
            Flash {
                seconds: 0.0,
                color: Color::WHITE,
            },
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
        if fighter.shield.is_some() {
            commands.entity(entity).with_child((
                ShieldPivot,
                Transform::default(),
                Visibility::default(),
                children![(
                    Mesh3d(shapes.shield.clone()),
                    MeshMaterial3d(shapes.steel.clone()),
                    Transform::from_xyz(0.0, 0.1, -radius - 0.1),
                )],
            ));
        }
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
            Action::Ready | Action::Guard | Action::Attack { .. } | Action::Bash { .. } => upright,
        };
    }
}

/// Poses the weapon from the attack's phase: wind up, sweep the arc, return to rest.
pub(crate) fn swing(
    armory: Armory,
    fighters: Query<(&Fighter, &ActionState, &Children)>,
    mut pivots: Query<&mut Transform, With<WeaponPivot>>,
) {
    for (fighter, state, children) in &fighters {
        let Some(arms) = armory.get(fighter) else {
            continue;
        };
        let attack = state
            .attack(arms)
            .filter(|_| matches!(state.action(), Action::Attack { .. }));
        let (angle, length) = match attack {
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

/// Holds the shield in front while guarding and punches it forward in a bash.
pub(crate) fn pose_shield(
    armory: Armory,
    fighters: Query<(&Fighter, &ActionState, &Children)>,
    mut pivots: Query<&mut Transform, With<ShieldPivot>>,
) {
    for (fighter, state, children) in &fighters {
        let Some(arms) = armory.get(fighter) else {
            continue;
        };
        let Some(shield) = arms.shield else {
            continue;
        };
        let thrust = match state.action() {
            Action::Guard => Some(0.0),
            Action::Bash { .. } => state.attack(arms).map(|(_, phase)| match phase {
                Phase::Startup(progress) => -0.2 * progress,
                Phase::Active(_) => 1.0,
                Phase::Recovery(progress) => 1.0 - progress,
            }),
            _ => None,
        };
        for child in children {
            if let Ok(mut pivot) = pivots.get_mut(*child) {
                let angle = if thrust.is_some() {
                    0.0
                } else {
                    SHIELD_REST_ANGLE
                };
                pivot.rotation = Quat::from_rotation_y(angle);
                pivot.scale.x = shield.guard.half_arc.radians() / SHIELD_HALF_ARC;
                pivot.translation.z = -BASH_THRUST * thrust.unwrap_or(0.0);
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
        flash.seconds = (flash.seconds - time.delta_secs()).max(0.0);
    }
    for hit in hits.read() {
        if let Ok(mut flash) = flashes.get_mut(hit.target) {
            *flash = Flash {
                seconds: FLASH_SECONDS,
                color: Flash::color_of(hit.outcome),
            };
        }
    }
}

pub(crate) fn tint(
    armory: Armory,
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
        let (Some(arms), Some(profile)) = (armory.get(fighter), profiles.get(&fighter.profile))
        else {
            continue;
        };
        let palette = Palette::of(*faction);
        let color = if flash.seconds > 0.0 {
            flash.color
        } else {
            match state.action() {
                Action::Dead => DEAD,
                Action::Stagger { .. } => STAGGERED,
                Action::Dodge { .. } if state.is_invulnerable(profile) => INVULNERABLE,
                _ => match state.attack(arms) {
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
