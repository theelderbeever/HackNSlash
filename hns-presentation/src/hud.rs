use bevy::prelude::*;
use hns_combat::{Faction, Health, Lock, Stamina};

use crate::body::BODY_HEIGHT;

const CONTROLS: &str = "Move: left stick / WASD     Face: right stick / cursor     Lock on: R3 / middle click\n\
                        Light: R1 / J / left click     Heavy: R2 / K / right click     \
                        Dodge: A or Cross / Space     Guard: L1 / Shift     Bash or rush: guard + light     \
                        Shield: D-pad / 1, 2";

const DOT_PIXELS: f32 = 10.0;
/// Metres between the top of the target's head and the lock dot.
const DOT_CLEARANCE: f32 = 0.35;

/// Marks the enemy the hero is locked on to.
#[derive(Component)]
pub(crate) struct LockDot;

#[derive(Component)]
pub(crate) struct BarFor(Entity);

/// What a bar measures.
#[derive(Component)]
pub(crate) enum Gauge {
    Health,
    Stamina,
}

#[derive(Component)]
pub(crate) struct Fill;

pub(crate) fn spawn_controls(mut commands: Commands) {
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            bottom: px(16),
            width: percent(100),
            justify_content: JustifyContent::Center,
            ..default()
        },
        children![(
            Text::new(CONTROLS),
            TextLayout::justify(Justify::Center),
            TextFont {
                font_size: FontSize::Px(15.0),
                ..default()
            },
            TextColor(Color::srgb(0.7, 0.72, 0.76)),
        )],
    ));
}

pub(crate) fn spawn_lock_dot(mut commands: Commands) {
    commands.spawn((
        LockDot,
        Node {
            position_type: PositionType::Absolute,
            display: Display::None,
            width: px(DOT_PIXELS),
            height: px(DOT_PIXELS),
            border_radius: BorderRadius::MAX,
            ..default()
        },
        BackgroundColor(Color::srgb(1.0, 0.1, 0.1)),
    ));
}

/// Drawn as UI so nothing in the arena can hide it.
pub(crate) fn place_lock_dot(
    lockers: Query<(&Lock, &Faction)>,
    bodies: Query<&Transform, With<Health>>,
    cameras: Query<(&Camera, &Transform), With<Camera3d>>,
    mut dots: Query<&mut Node, With<LockDot>>,
) {
    let target = lockers
        .iter()
        .filter(|(_, faction)| **faction == Faction::Heroes)
        .find_map(|(lock, _)| lock.target());
    let spot = target.and_then(|target| {
        let ground = bodies.get(target).ok()?.translation.with_y(0.0);
        let (camera, transform) = cameras.single().ok()?;
        // The camera has no parent, and its `GlobalTransform` is still last frame's.
        camera
            .world_to_viewport(
                &GlobalTransform::from(*transform),
                ground + Vec3::Y * (BODY_HEIGHT + DOT_CLEARANCE),
            )
            .ok()
    });
    for mut node in &mut dots {
        match spot {
            Some(spot) => {
                node.display = Display::Flex;
                node.left = px(spot.x - DOT_PIXELS / 2.0);
                node.top = px(spot.y - DOT_PIXELS / 2.0);
            }
            None if node.display != Display::None => node.display = Display::None,
            None => {}
        }
    }
}

pub(crate) fn add_bars(mut commands: Commands, fighters: Query<(Entity, &Faction), Added<Health>>) {
    for (entity, faction) in &fighters {
        match faction {
            Faction::Foes => {
                let red = Color::srgb(0.8, 0.2, 0.2);
                commands.spawn(bar(entity, Gauge::Health, (px(24), auto()), px(14), red));
            }
            Faction::Heroes => {
                let green = Color::srgb(0.25, 0.75, 0.4);
                let yellow = Color::srgb(0.9, 0.75, 0.25);
                commands.spawn(bar(entity, Gauge::Health, (auto(), px(74)), px(14), green));
                commands.spawn(bar(
                    entity,
                    Gauge::Stamina,
                    (auto(), px(60)),
                    px(10),
                    yellow,
                ));
            }
        }
    }
}

fn bar(
    owner: Entity,
    gauge: Gauge,
    (top, bottom): (Val, Val),
    height: Val,
    color: Color,
) -> impl Bundle {
    (
        BarFor(owner),
        gauge,
        Node {
            position_type: PositionType::Absolute,
            top,
            bottom,
            left: percent(30),
            width: percent(40),
            height,
            padding: UiRect::all(px(2)),
            ..default()
        },
        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.7)),
        children![(
            Fill,
            Node {
                width: percent(100),
                height: percent(100),
                ..default()
            },
            BackgroundColor(color),
        )],
    )
}

pub(crate) fn update_bars(
    mut commands: Commands,
    fighters: Query<(&Health, &Stamina)>,
    bars: Query<(Entity, &BarFor, &Gauge, &Children)>,
    mut fills: Query<&mut Node, With<Fill>>,
) {
    for (bar, owner, gauge, children) in &bars {
        let Ok((health, stamina)) = fighters.get(owner.0) else {
            commands.entity(bar).despawn();
            continue;
        };
        let fraction = match gauge {
            Gauge::Health => health.fraction(),
            Gauge::Stamina => stamina.fraction(),
        };
        for child in children {
            if let Ok(mut node) = fills.get_mut(*child) {
                node.width = percent(fraction * 100.0);
            }
        }
    }
}
