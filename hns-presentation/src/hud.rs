use bevy::prelude::*;
use hns_combat::{Faction, Health};

const CONTROLS: &str = "Move: left stick / WASD     Face: right stick / cursor\n\
                        Light: R1 / J / left click     Heavy: R2 / K / right click     \
                        Dodge: A or Cross / Space";

#[derive(Component)]
pub(crate) struct BarFor(Entity);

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

pub(crate) fn add_bars(mut commands: Commands, fighters: Query<(Entity, &Faction), Added<Health>>) {
    for (entity, faction) in &fighters {
        let (top, bottom, color) = match faction {
            Faction::Foes => (px(24), auto(), Color::srgb(0.8, 0.2, 0.2)),
            Faction::Heroes => (auto(), px(56), Color::srgb(0.25, 0.75, 0.4)),
        };
        commands.spawn((
            BarFor(entity),
            Node {
                position_type: PositionType::Absolute,
                top,
                bottom,
                left: percent(30),
                width: percent(40),
                height: px(14),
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
        ));
    }
}

pub(crate) fn update_bars(
    mut commands: Commands,
    fighters: Query<&Health>,
    bars: Query<(Entity, &BarFor, &Children)>,
    mut fills: Query<&mut Node, With<Fill>>,
) {
    for (bar, owner, children) in &bars {
        let Ok(health) = fighters.get(owner.0) else {
            commands.entity(bar).despawn();
            continue;
        };
        for child in children {
            if let Ok(mut node) = fills.get_mut(*child) {
                node.width = percent(health.fraction() * 100.0);
            }
        }
    }
}
