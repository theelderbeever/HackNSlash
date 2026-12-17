//! The capsule demo: one hero against one foe, repeated until you quit.

use bevy::prelude::*;
use hns_ai::{Brain, Temperament};
use hns_combat::{
    ActionState, Arena, CombatSystems, Facing, Faction, Fighter, FighterProfile, Position, Shield,
    Weapon,
};
use hns_player::PlayerControlled;

use crate::config;

pub struct DuelPlugin {
    pub settings: config::Duel,
    /// Hands the hero to the AI as well.
    pub spectate: bool,
}

/// Shields the player can swap between, with the buttons that pick them.
const SHIELDS: [(GamepadButton, KeyCode, &str); 2] = [
    (
        GamepadButton::DPadLeft,
        KeyCode::Digit1,
        "shields/buckler.shield.ron",
    ),
    (
        GamepadButton::DPadRight,
        KeyCode::Digit2,
        "shields/tower.shield.ron",
    ),
];

#[derive(Resource)]
struct Duel {
    settings: config::Duel,
    spectate: bool,
    hero: Handle<FighterProfile>,
    sword: Handle<Weapon>,
    shields: [Handle<Shield>; SHIELDS.len()],
    /// Index of the chosen shield. Kept between rounds.
    chosen: usize,
    sentinel: Handle<FighterProfile>,
    glaive: Handle<Weapon>,
    temperament: Handle<Temperament>,
}

impl Plugin for DuelPlugin {
    fn build(&self, app: &mut App) {
        let assets = app.world().resource::<AssetServer>();
        let duel = Duel {
            settings: self.settings,
            spectate: self.spectate,
            hero: assets.load("fighters/hero.fighter.ron"),
            sword: assets.load("weapons/sword.weapon.ron"),
            shields: SHIELDS.map(|(.., path)| assets.load(path)),
            chosen: 0,
            sentinel: assets.load("fighters/sentinel.fighter.ron"),
            glaive: assets.load("weapons/glaive.weapon.ron"),
            temperament: assets.load("brains/sentinel.brain.ron"),
        };
        app.insert_resource(Arena {
            radius: self.settings.arena_radius,
        })
        .insert_resource(duel)
        .add_systems(Startup, start)
        .add_systems(
            Update,
            choose_shield.run_if(resource_exists::<ButtonInput<KeyCode>>),
        )
        .add_systems(
            FixedUpdate,
            (
                swap_shield.before(CombatSystems),
                rematch.after(CombatSystems),
            ),
        );
    }
}

fn start(mut commands: Commands, duel: Res<Duel>) {
    duel.spawn(&mut commands);
}

fn choose_shield(
    mut duel: ResMut<Duel>,
    gamepads: Query<&Gamepad>,
    keys: Res<ButtonInput<KeyCode>>,
) {
    let chosen = SHIELDS.iter().position(|(button, key, _)| {
        keys.just_pressed(*key) || gamepads.iter().any(|pad| pad.just_pressed(*button))
    });
    if let Some(chosen) = chosen {
        duel.chosen = chosen;
    }
}

/// Hands the player the chosen shield, waiting for any attack to finish with the current one.
fn swap_shield(
    duel: Res<Duel>,
    mut players: Query<(&mut Fighter, &ActionState), With<PlayerControlled>>,
) {
    let chosen = &duel.shields[duel.chosen];
    for (mut fighter, state) in &mut players {
        if !state.is_attacking() && fighter.shield.as_ref() != Some(chosen) {
            fighter.shield = Some(chosen.clone());
        }
    }
}

/// Starts a new round shortly after someone dies.
fn rematch(
    mut commands: Commands,
    time: Res<Time>,
    duel: Res<Duel>,
    mut waited: Local<f32>,
    fighters: Query<(Entity, &ActionState)>,
) {
    if !fighters.iter().any(|(_, state)| state.is_dead()) {
        *waited = 0.0;
        return;
    }
    *waited += time.delta_secs();
    if *waited >= duel.settings.rematch_seconds {
        for (entity, _) in &fighters {
            commands.entity(entity).despawn();
        }
        duel.spawn(&mut commands);
    }
}

impl Duel {
    fn spawn(&self, commands: &mut Commands) {
        let offset = Vec2::X * self.settings.separation / 2.0;
        let mut hero = commands.spawn((
            Name::new("Hero"),
            Fighter {
                profile: self.hero.clone(),
                weapon: self.sword.clone(),
                shield: Some(self.shields[self.chosen].clone()),
            },
            Faction::Heroes,
            Position::at(-offset),
            Facing(Dir2::X),
        ));
        if self.spectate {
            hero.insert(Brain::new(self.temperament.clone()));
        } else {
            hero.insert(PlayerControlled);
        }
        commands.spawn((
            Name::new("Sentinel"),
            Fighter {
                profile: self.sentinel.clone(),
                weapon: self.glaive.clone(),
                shield: None,
            },
            Faction::Foes,
            Position::at(offset),
            Facing(Dir2::NEG_X),
            Brain::new(self.temperament.clone()),
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use hns_ai::AiPlugin;
    use hns_combat::{CombatPlugin, Health, HitLanded, HitOutcome, Intents};

    use super::*;

    #[derive(Resource)]
    struct Landed {
        hits: u32,
        staggers: u32,
        kills: u32,
    }

    fn count(mut landed: ResMut<Landed>, mut hits: MessageReader<HitLanded>) {
        for hit in hits.read() {
            landed.hits += 1;
            if let HitOutcome::Struck { staggered, lethal } = hit.outcome {
                landed.staggers += u32::from(staggered);
                landed.kills += u32::from(lethal);
            }
        }
    }

    /// Runs the shipped assets with no window, waiting for them to load first.
    fn headless(spectate: bool) -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            CombatPlugin,
            AiPlugin,
            DuelPlugin {
                settings: config::Config::load(None).unwrap().duel,
                spectate,
            },
        ))
        .insert_resource(Landed {
            hits: 0,
            staggers: 0,
            kills: 0,
        })
        .add_systems(FixedUpdate, count.after(CombatSystems));

        let deadline = Instant::now() + Duration::from_secs(10);
        let mut admitted = app.world_mut().query::<&Health>();
        while admitted.iter(app.world()).count() < 2
            || app.world().resource::<Assets<Temperament>>().is_empty()
            || app.world().resource::<Assets<Weapon>>().len() < 2
            || app.world().resource::<Assets<Shield>>().len() < SHIELDS.len()
        {
            assert!(Instant::now() < deadline, "shipped assets did not load");
            app.update();
        }
        app
    }

    fn tick(app: &mut App, count: u32) {
        for _ in 0..count {
            app.world_mut().run_schedule(FixedPreUpdate);
            app.world_mut().run_schedule(FixedUpdate);
        }
    }

    #[test]
    fn ai_fights_itself_to_a_finish_with_shipped_assets() {
        let mut app = headless(true);
        tick(&mut app, 60 * 120);
        let landed = app.world().resource::<Landed>();
        assert!(landed.kills > 0, "{} hits", landed.hits);
        assert!(landed.staggers > 0);
    }

    #[test]
    fn bull_rush_closes_the_distance_and_connects() {
        let mut app = headless(false);
        app.world_mut().resource_mut::<Duel>().chosen = 1;
        let mut heroes = app
            .world_mut()
            .query_filtered::<(Entity, &Position), With<PlayerControlled>>();
        let (hero, start) = heroes.single(app.world()).unwrap();
        let start = start.get();
        // Let the sentinel walk into rushing distance, but not into its own.
        tick(&mut app, 25);
        let mut intents = app.world_mut().get_mut::<Intents>(hero).unwrap();
        intents.guard(true);
        intents.request(hns_combat::Command::Light);
        tick(&mut app, 50);
        assert!(app.world().get::<Position>(hero).unwrap().get().x > start.x + 1.0);
        assert!(app.world().resource::<Landed>().hits > 0);
    }

    #[test]
    fn sentinel_defeats_a_player_who_does_nothing() {
        let mut app = headless(false);
        tick(&mut app, 60 * 60);
        assert!(app.world().resource::<Landed>().kills > 0);
        let mut intents = app
            .world_mut()
            .query_filtered::<&Intents, With<PlayerControlled>>();
        assert!(
            intents
                .iter(app.world())
                .all(|intents| intents.movement() == Vec2::ZERO)
        );
    }
}
