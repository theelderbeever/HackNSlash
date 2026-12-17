use bevy::{ecs::query::QueryData, prelude::*};
use hns_core::RonAssetPlugin;

use crate::{
    Action, ActionState, Facing, Faction, Fighter, FighterProfile, Health, Hitstop, Impact,
    Intents, Lock, Phase, Poise, Position, Strike, Weapon, action::Accepted, intent::CommandBuffer,
    lock::update_locks,
};

/// Every duration in combat data counts these ticks, so changing it rescales all timings.
pub const SIMULATION_HZ: u16 = 60;

/// Share of knockback speed kept each tick. Lower stops sooner over the same distance.
const KNOCKBACK_RETAINED: f32 = 0.82;

/// Runs the combat simulation in `FixedUpdate`. Must be added after Bevy's `AssetPlugin`, and
/// needs an [`Arena`] resource.
pub struct CombatPlugin;

/// Contains all combat systems. Write [`Intents`] before it and read results after it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CombatSystems;

/// The circular area fighters cannot leave.
#[derive(Resource, Debug, Clone, Copy)]
pub struct Arena {
    pub radius: f32,
}

/// An attack connected.
#[derive(Message, Debug, Clone, Copy)]
pub struct HitLanded {
    pub attacker: Entity,
    pub target: Entity,
    pub impact: Impact,
    pub staggered: bool,
    pub lethal: bool,
}

impl Plugin for CombatPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            RonAssetPlugin::<Weapon>::new(),
            RonAssetPlugin::<FighterProfile>::new(),
        ))
        .insert_resource(Time::<Fixed>::from_hz(f64::from(SIMULATION_HZ)))
        .add_message::<HitLanded>()
        .add_systems(
            FixedUpdate,
            (
                admit_fighters,
                update_locks,
                advance_actions,
                move_fighters,
                separate_bodies,
                thaw,
                resolve_hits,
            )
                .chain()
                .in_set(CombatSystems),
        );
    }
}

/// Velocity left over from being hit, in metres per tick.
#[derive(Component, Debug)]
pub(crate) struct Knockback(Vec2);

impl Knockback {
    pub(crate) fn none() -> Self {
        Self(Vec2::ZERO)
    }

    /// Starts a slide that covers `distance` before friction stops it.
    fn push(&mut self, direction: Vec2, distance: f32) {
        self.0 = direction * distance * (1.0 - KNOCKBACK_RETAINED);
    }

    fn step(&mut self) -> Vec2 {
        let step = self.0;
        self.0 *= KNOCKBACK_RETAINED;
        step
    }
}

fn admit_fighters(
    mut commands: Commands,
    profiles: Res<Assets<FighterProfile>>,
    fighters: Query<(Entity, &Fighter), Without<Health>>,
) {
    for (entity, fighter) in &fighters {
        if let Some(profile) = profiles.get(&fighter.profile) {
            commands
                .entity(entity)
                .insert((Health::full(profile.health), Poise::full()));
        }
    }
}

struct Target {
    faction: Faction,
    position: Vec2,
}

#[derive(QueryData)]
#[query_data(mutable)]
struct Actor {
    fighter: &'static Fighter,
    faction: &'static Faction,
    position: &'static Position,
    hitstop: &'static Hitstop,
    lock: &'static Lock,
    facing: &'static mut Facing,
    intents: &'static mut Intents,
    buffer: &'static mut CommandBuffer,
    state: &'static mut ActionState,
    poise: &'static mut Poise,
}

fn advance_actions(
    weapons: Res<Assets<Weapon>>,
    profiles: Res<Assets<FighterProfile>>,
    mut targets: Local<Vec<Target>>,
    mut actors: Query<Actor>,
) {
    targets.clear();
    targets.extend(
        actors
            .iter()
            .filter(|actor| !actor.state.is_dead())
            .map(|actor| Target {
                faction: *actor.faction,
                position: actor.position.get(),
            }),
    );

    for mut actor in &mut actors {
        // Commands are taken even while frozen, so hitstop never swallows a press.
        if let Some(command) = actor.intents.take_command() {
            actor.buffer.push(command);
        }
        if actor.hitstop.is_frozen() {
            continue;
        }
        let (Some(weapon), Some(profile)) = (
            weapons.get(&actor.fighter.weapon),
            profiles.get(&actor.fighter.profile),
        ) else {
            continue;
        };

        actor.poise.recover(profile.poise_recovery);
        actor.state.advance(weapon, profile);

        let accepted = actor
            .buffer
            .peek()
            .and_then(|command| actor.state.accept(command, weapon));
        match accepted {
            Some(Accepted::Attack(id)) => {
                actor.facing.0 = actor.intents.tracked(actor.lock).unwrap_or_else(|| {
                    let wanted = actor.intents.heading().unwrap_or(actor.facing.0);
                    let origin = actor.position.get();
                    aim(profile, *actor.faction, origin, wanted, &targets)
                });
                actor.state.begin(Action::Attack { id, tick: 0 });
                actor.buffer.clear();
            }
            Some(Accepted::Dodge) => {
                // Dodge along movement rather than focus, so a fighter can circle its target.
                let direction = Dir2::new(actor.intents.movement()).unwrap_or(actor.facing.0);
                actor.state.begin(Action::Dodge { direction, tick: 0 });
                actor.buffer.clear();
            }
            None => actor.buffer.age(profile.buffer),
        }
    }
}

/// The direction of the nearest enemy inside the aim cone, or `wanted` when there is none.
fn aim(
    profile: &FighterProfile,
    faction: Faction,
    origin: Vec2,
    wanted: Dir2,
    targets: &[Target],
) -> Dir2 {
    targets
        .iter()
        .filter(|target| target.faction != faction)
        .filter_map(|target| Dir2::new_and_length(target.position - origin).ok())
        .filter(|(direction, distance)| {
            *distance <= profile.aim.range.get()
                && wanted.angle_to(**direction).abs() <= profile.aim.half_arc.radians()
        })
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map_or(wanted, |(direction, _)| direction)
}

#[derive(QueryData)]
#[query_data(mutable)]
struct Mover {
    fighter: &'static Fighter,
    intents: &'static Intents,
    lock: &'static Lock,
    state: &'static ActionState,
    hitstop: &'static Hitstop,
    position: &'static mut Position,
    facing: &'static mut Facing,
    knockback: &'static mut Knockback,
}

fn move_fighters(
    weapons: Res<Assets<Weapon>>,
    profiles: Res<Assets<FighterProfile>>,
    mut movers: Query<Mover, With<Health>>,
) {
    let tick_seconds = f32::from(SIMULATION_HZ).recip();
    for mut mover in &mut movers {
        mover.position.begin_tick();
        if mover.hitstop.is_frozen() {
            continue;
        }
        let (Some(weapon), Some(profile)) = (
            weapons.get(&mover.fighter.weapon),
            profiles.get(&mover.fighter.profile),
        ) else {
            continue;
        };

        let step = match mover.state.action() {
            Action::Ready => {
                let tracked = mover.intents.tracked(mover.lock);
                if let Some(heading) = tracked.or_else(|| mover.intents.heading()) {
                    let max_turn = profile.turn_speed.get().to_radians() * tick_seconds;
                    mover.facing.turn_toward(heading, max_turn);
                }
                mover.intents.movement() * profile.speed.get() * tick_seconds
            }
            Action::Attack { .. } => match mover.state.attack(weapon) {
                Some((attack, Phase::Startup(_) | Phase::Active(_))) => {
                    let ticks = attack.startup + attack.active.get();
                    mover.facing.0 * (attack.lunge.get() / f32::from(ticks))
                }
                _ => Vec2::ZERO,
            },
            Action::Dodge { direction, tick } if tick < profile.dodge.travel.get() => {
                direction * (profile.dodge.distance.get() / f32::from(profile.dodge.travel.get()))
            }
            Action::Dodge { .. } | Action::Stagger { .. } | Action::Dead => Vec2::ZERO,
        };
        let slide = mover.knockback.step();
        mover.position.shift(step + slide);
    }
}

fn separate_bodies(
    arena: Res<Arena>,
    profiles: Res<Assets<FighterProfile>>,
    mut fighters: Query<(&Fighter, &ActionState, &mut Position), With<Health>>,
) {
    let mut pairs = fighters.iter_combinations_mut();
    while let Some([(a, a_state, mut a_position), (b, b_state, mut b_position)]) =
        pairs.fetch_next()
    {
        if a_state.is_dead() || b_state.is_dead() {
            continue;
        }
        let (Some(a), Some(b)) = (profiles.get(&a.profile), profiles.get(&b.profile)) else {
            continue;
        };
        let offset = b_position.get() - a_position.get();
        let overlap = a.radius.get() + b.radius.get() - offset.length();
        if overlap > 0.0 {
            let push = offset.try_normalize().unwrap_or(Vec2::X) * overlap / 2.0;
            a_position.shift(-push);
            b_position.shift(push);
        }
    }

    for (fighter, _, mut position) in &mut fighters {
        if let Some(profile) = profiles.get(&fighter.profile) {
            position.confine(arena.radius - profile.radius.get());
        }
    }
}

fn thaw(mut fighters: Query<&mut Hitstop>) {
    for mut hitstop in &mut fighters {
        if hitstop.is_frozen() {
            hitstop.thaw();
        }
    }
}

struct Hit {
    attacker: Entity,
    target: Entity,
    direction: Vec2,
    impact: Impact,
}

#[derive(QueryData)]
#[query_data(mutable)]
struct Combatant {
    entity: Entity,
    fighter: &'static Fighter,
    faction: &'static Faction,
    position: &'static Position,
    facing: &'static Facing,
    state: &'static mut ActionState,
    health: &'static mut Health,
    poise: &'static mut Poise,
    hitstop: &'static mut Hitstop,
    knockback: &'static mut Knockback,
    buffer: &'static mut CommandBuffer,
}

/// Finds every hit before applying any, so fighters that strike on the same tick trade blows
/// instead of the first one in query order winning.
fn resolve_hits(
    weapons: Res<Assets<Weapon>>,
    profiles: Res<Assets<FighterProfile>>,
    mut hits: Local<Vec<Hit>>,
    mut landed: MessageWriter<HitLanded>,
    mut combatants: Query<Combatant>,
) {
    for attacker in &combatants {
        let Some(weapon) = weapons.get(&attacker.fighter.weapon) else {
            continue;
        };
        let Some((attack, Phase::Active(_))) = attacker.state.attack(weapon) else {
            continue;
        };
        let strike = Strike {
            origin: attacker.position.get(),
            facing: attacker.facing.0,
            reach: attack.reach,
            half_arc: attack.half_arc,
        };
        for target in &combatants {
            let Some(profile) = profiles.get(&target.fighter.profile) else {
                continue;
            };
            if target.faction != attacker.faction
                && !attacker.state.has_struck(target.entity)
                && !target.state.is_invulnerable(profile)
                && strike.hits(target.position.get(), profile.radius.get())
            {
                hits.push(Hit {
                    attacker: attacker.entity,
                    target: target.entity,
                    direction: (target.position.get() - strike.origin)
                        .try_normalize()
                        .unwrap_or(*strike.facing),
                    impact: attack.impact,
                });
            }
        }
    }

    for hit in hits.drain(..) {
        if let Ok(mut attacker) = combatants.get_mut(hit.attacker) {
            attacker.state.record_strike(hit.target);
            attacker.hitstop.freeze(hit.impact.hitstop);
        }
        let Ok(mut target) = combatants.get_mut(hit.target) else {
            continue;
        };
        let Some(profile) = profiles.get(&target.fighter.profile) else {
            continue;
        };
        // Two attackers can kill the same target on one tick.
        if target.state.is_dead() {
            continue;
        }

        target.health.damage(hit.impact.damage);
        target.hitstop.freeze(hit.impact.hitstop);
        let lethal = target.health.is_depleted();
        let staggered = target.poise.damage(hit.impact.poise, profile.poise);
        if lethal || staggered {
            target.state.begin(if lethal {
                Action::Dead
            } else {
                Action::Stagger {
                    remaining: hit.impact.stagger,
                }
            });
            target.buffer.clear();
            target
                .knockback
                .push(hit.direction, hit.impact.knockback.get());
        }
        landed.write(HitLanded {
            attacker: hit.attacker,
            target: hit.target,
            impact: hit.impact,
            staggered,
            lethal,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, fighter::tests::brawler, weapon::tests::fists};

    /// Two identical fighters facing each other within reach.
    struct Duel {
        app: App,
        hero: Entity,
        foe: Entity,
    }

    impl Duel {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins((MinimalPlugins, AssetPlugin::default(), CombatPlugin))
                .insert_resource(Arena { radius: 20.0 });
            let profile = app
                .world_mut()
                .resource_mut::<Assets<FighterProfile>>()
                .add(brawler());
            let weapon = app
                .world_mut()
                .resource_mut::<Assets<Weapon>>()
                .add(fists());
            let mut spawn = |faction, x, facing| {
                app.world_mut()
                    .spawn((
                        Fighter {
                            profile: profile.clone(),
                            weapon: weapon.clone(),
                        },
                        faction,
                        Position::at(Vec2::new(x, 0.0)),
                        Facing(facing),
                    ))
                    .id()
            };
            let hero = spawn(Faction::Heroes, 0.0, Dir2::X);
            let foe = spawn(Faction::Foes, 1.5, Dir2::NEG_X);
            let mut duel = Self { app, hero, foe };
            duel.ticks(1);
            duel
        }

        fn ticks(&mut self, count: u16) {
            for _ in 0..count {
                self.app.world_mut().run_schedule(FixedUpdate);
            }
        }

        fn request(&mut self, fighter: Entity, command: Command) {
            self.app
                .world_mut()
                .get_mut::<Intents>(fighter)
                .unwrap()
                .request(command);
        }

        fn get<C: Component>(&self, fighter: Entity) -> &C {
            self.app.world().get(fighter).unwrap()
        }
    }

    impl Duel {
        /// Adds another foe by copying the first one's assets.
        fn add_foe(&mut self, at: Vec2) -> Entity {
            let fighter = self.get::<Fighter>(self.foe);
            let fighter = Fighter {
                profile: fighter.profile.clone(),
                weapon: fighter.weapon.clone(),
            };
            let foe = self
                .app
                .world_mut()
                .spawn((fighter, Faction::Foes, Position::at(at), Facing(Dir2::X)))
                .id();
            self.ticks(1);
            foe
        }

        fn intents(&mut self) -> Mut<'_, Intents> {
            self.app.world_mut().get_mut(self.hero).unwrap()
        }

        fn locked(&self) -> Option<Entity> {
            self.get::<Lock>(self.hero).target()
        }

        fn faces(&self, direction: Vec2) -> bool {
            self.get::<Facing>(self.hero).0.dot(direction) > 0.99
        }
    }

    #[test]
    fn lock_tracks_its_target_and_toggles_off() {
        let mut duel = Duel::new();
        duel.intents().toggle_lock();
        duel.ticks(1);
        assert_eq!(duel.locked(), Some(duel.foe));

        *duel.app.world_mut().get_mut(duel.foe).unwrap() = Position::at(Vec2::new(0.0, 4.0));
        // Movement must not turn a locked fighter.
        duel.intents().steer(Vec2::NEG_X * 0.01);
        duel.ticks(30);
        assert!(duel.faces(Vec2::Y));

        duel.intents().toggle_lock();
        duel.ticks(1);
        assert_eq!(duel.locked(), None);
    }

    #[test]
    fn attacks_go_to_the_locked_enemy_unless_focus_overrides_it() {
        for (focus, expected) in [(None, Vec2::X), (Some(Dir2::Y), Vec2::Y)] {
            let mut duel = Duel::new();
            duel.add_foe(Vec2::new(0.0, 1.2));
            duel.intents().toggle_lock();
            duel.ticks(1);
            assert_eq!(duel.locked(), Some(duel.foe));
            duel.intents().focus(focus);
            duel.request(duel.hero, Command::Light);
            duel.ticks(1);
            assert!(duel.faces(expected), "{focus:?}");
        }
    }

    #[test]
    fn retarget_moves_the_lock_only_to_an_enemy_in_that_direction() {
        let mut duel = Duel::new();
        let other = duel.add_foe(Vec2::new(0.0, 5.0));
        // Without a lock there is nothing to move.
        duel.intents().retarget(Dir2::Y);
        duel.ticks(1);
        assert_eq!(duel.locked(), None);

        duel.intents().toggle_lock();
        duel.ticks(1);
        duel.intents().retarget(Dir2::NEG_X);
        duel.ticks(1);
        assert_eq!(duel.locked(), Some(duel.foe));
        duel.intents().retarget(Dir2::Y);
        duel.ticks(1);
        assert_eq!(duel.locked(), Some(other));
    }

    #[test]
    fn lock_passes_on_at_death_but_drops_out_of_range() {
        let mut duel = Duel::new();
        let other = duel.add_foe(Vec2::new(0.0, 5.0));
        duel.intents().toggle_lock();
        duel.ticks(1);
        duel.app
            .world_mut()
            .get_mut::<ActionState>(duel.foe)
            .unwrap()
            .begin(Action::Dead);
        duel.ticks(1);
        assert_eq!(duel.locked(), Some(other));

        *duel.app.world_mut().get_mut(other).unwrap() = Position::at(Vec2::new(0.0, 15.0));
        duel.ticks(1);
        assert_eq!(duel.locked(), None);
    }

    #[test]
    fn one_swing_hits_once() {
        let mut duel = Duel::new();
        duel.request(duel.hero, Command::Light);
        duel.ticks(40);
        assert_eq!(duel.get::<Health>(duel.foe).fraction(), 0.9);
    }

    #[test]
    fn early_press_is_buffered_into_the_follow_up() {
        let mut duel = Duel::new();
        duel.request(duel.hero, Command::Light);
        duel.ticks(4);
        duel.request(duel.hero, Command::Light);
        duel.ticks(40);
        // Jab for 10, then cross for 25.
        assert_eq!(duel.get::<Health>(duel.foe).fraction(), 0.65);
    }

    #[test]
    fn hitstop_freezes_both_fighters() {
        let mut duel = Duel::new();
        duel.request(duel.hero, Command::Light);
        duel.ticks(5);
        let frozen = duel.get::<ActionState>(duel.hero).action();
        assert!(duel.get::<Hitstop>(duel.hero).is_frozen());
        assert!(duel.get::<Hitstop>(duel.foe).is_frozen());
        duel.ticks(3);
        assert_eq!(duel.get::<ActionState>(duel.hero).action(), frozen);
        duel.ticks(1);
        assert_ne!(duel.get::<ActionState>(duel.hero).action(), frozen);
    }

    #[test]
    fn simultaneous_hits_trade() {
        let mut duel = Duel::new();
        duel.request(duel.hero, Command::Heavy);
        duel.request(duel.foe, Command::Heavy);
        duel.ticks(10);
        for fighter in [duel.hero, duel.foe] {
            assert_eq!(duel.get::<Health>(fighter).fraction(), 0.75);
            assert!(matches!(
                duel.get::<ActionState>(fighter).action(),
                Action::Stagger { .. }
            ));
        }
    }

    #[test]
    fn dodging_through_an_attack_avoids_it() {
        let mut duel = Duel::new();
        duel.request(duel.hero, Command::Light);
        duel.ticks(3);
        duel.request(duel.foe, Command::Dodge);
        duel.ticks(20);
        assert_eq!(duel.get::<Health>(duel.foe).fraction(), 1.0);
    }

    #[test]
    fn dodge_goes_forward_unless_steered() {
        for (steer, expected) in [(Vec2::ZERO, Vec2::NEG_X), (Vec2::Y, Vec2::Y)] {
            let mut duel = Duel::new();
            let mut intents = duel.app.world_mut().get_mut::<Intents>(duel.foe).unwrap();
            intents.focus(Some(Dir2::NEG_X));
            intents.steer(steer);
            duel.request(duel.foe, Command::Dodge);
            duel.ticks(1);
            let Action::Dodge { direction, .. } = duel.get::<ActionState>(duel.foe).action() else {
                panic!("not dodging");
            };
            assert!(direction.dot(expected) > 0.999, "{direction:?}");
        }
    }

    #[test]
    fn heavy_hit_staggers_and_knocks_back() {
        let mut duel = Duel::new();
        duel.request(duel.hero, Command::Heavy);
        duel.ticks(60);
        let x = duel.get::<Position>(duel.foe).get().x;
        assert!((3.3..3.55).contains(&x), "{x}");
    }

    #[test]
    fn fighters_stay_in_the_arena() {
        let mut duel = Duel::new();
        duel.app
            .world_mut()
            .get_mut::<Intents>(duel.foe)
            .unwrap()
            .steer(Vec2::X);
        duel.ticks(600);
        assert!(duel.get::<Position>(duel.foe).get().length() <= 19.5 + 1e-3);
    }
}
