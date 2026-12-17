//! The capsule demo: one hero against one foe, repeated until you quit.

use bevy::prelude::*;
use hns_ai::{Brain, Temperament};
use hns_combat::{
    ActionState, Arena, CombatSystems, Facing, Faction, Fighter, FighterProfile, Position, Weapon,
};
use hns_player::PlayerControlled;

use crate::config;

pub struct DuelPlugin {
    pub settings: config::Duel,
    /// Hands the hero to the AI as well.
    pub spectate: bool,
}

#[derive(Resource)]
struct Duel {
    settings: config::Duel,
    spectate: bool,
    hero: Handle<FighterProfile>,
    sword: Handle<Weapon>,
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
            sentinel: assets.load("fighters/sentinel.fighter.ron"),
            glaive: assets.load("weapons/glaive.weapon.ron"),
            temperament: assets.load("brains/sentinel.brain.ron"),
        };
        app.insert_resource(Arena {
            radius: self.settings.arena_radius,
        })
        .insert_resource(duel)
        .add_systems(Startup, start)
        .add_systems(FixedUpdate, rematch.after(CombatSystems));
    }
}

fn start(mut commands: Commands, duel: Res<Duel>) {
    duel.spawn(&mut commands);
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
    use hns_combat::{CombatPlugin, Health, HitLanded, Intents};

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
            landed.staggers += u32::from(hit.staggered);
            landed.kills += u32::from(hit.lethal);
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
