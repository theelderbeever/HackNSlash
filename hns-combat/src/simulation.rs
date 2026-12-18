use bevy::{ecs::query::QueryData, prelude::*};
use hns_core::RonAssetPlugin;

use crate::{
    Action, ActionState, Armory, Facing, Faction, Fighter, FighterProfile, Guard, Health, Hitstop,
    Impact, Intents, Lock, Parry, Phase, Poise, Position, Shield, Stamina, Strike, Weapon,
    action::Accepted, intent::CommandBuffer, lock::update_locks,
};

/// Ticks in a second of game time. Durations in combat data count ticks, and per-second values are
/// converted with this. To change the pace of the game, run Bevy's `Time<Virtual>` faster or slower
/// instead: changing this would change what every per-second value means.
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

/// An attack connected, whether or not it was defended.
#[derive(Message, Debug, Clone, Copy)]
pub struct HitLanded {
    pub attacker: Entity,
    pub target: Entity,
    pub impact: Impact,
    pub outcome: HitOutcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitOutcome {
    Struck { staggered: bool, lethal: bool },
    Blocked,
    GuardBroken,
    Parried,
}

impl Plugin for CombatPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            RonAssetPlugin::<Weapon>::new(),
            RonAssetPlugin::<Shield>::new(),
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
            commands.entity(entity).insert((
                Health::full(profile.health),
                Poise::full(),
                Stamina::full(profile.stamina.max),
            ));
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
    stamina: &'static mut Stamina,
}

fn advance_actions(
    armory: Armory,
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
        // Presses are taken even while frozen, so hitstop never swallows a press.
        if let Some(command) = actor.intents.take_command() {
            actor.buffer.push(command);
        }
        let guard_pressed = actor.intents.take_guard_press();
        let (Some(arms), Some(profile)) = (
            armory.get(actor.fighter),
            profiles.get(&actor.fighter.profile),
        ) else {
            continue;
        };
        if guard_pressed && let Some(parry) = arms.shield.and_then(|shield| shield.parry) {
            actor.state.open_parry(parry);
        }
        if actor.hitstop.is_frozen() {
            continue;
        }

        actor.poise.recover(profile.poise_recovery);
        actor.state.advance(arms, profile);
        if actor.state.action() != Action::Guard {
            actor.stamina.recover(profile.stamina);
        }

        let guarding = actor.intents.is_guarding();
        // An unaffordable attack stays buffered, in case stamina recovers in time.
        let accepted = actor
            .buffer
            .peek()
            .and_then(|command| actor.state.accept(command, guarding, arms))
            .and_then(|accepted| {
                let attack = match accepted {
                    Accepted::Attack(id) => arms.weapon.get(id)?,
                    Accepted::Bash => &arms.shield?.bash,
                    Accepted::Dodge => return Some((accepted, None)),
                };
                actor
                    .stamina
                    .can_afford(attack.stamina)
                    .then_some((accepted, Some(attack.stamina)))
            });
        if let Some((_, Some(cost))) = accepted {
            actor.stamina.spend(cost.get());
        }
        match accepted.map(|(accepted, _)| accepted) {
            Some(attack @ (Accepted::Attack(_) | Accepted::Bash)) => {
                actor.facing.0 = actor.intents.tracked(actor.lock).unwrap_or_else(|| {
                    let wanted = actor.intents.heading().unwrap_or(actor.facing.0);
                    let origin = actor.position.get();
                    aim(profile, *actor.faction, origin, wanted, &targets)
                });
                let action = match attack {
                    Accepted::Attack(id) => Action::Attack { id, tick: 0 },
                    _ => Action::Bash { tick: 0 },
                };
                actor.state.begin_attack(action, actor.position.get());
                actor.buffer.clear();
            }
            Some(Accepted::Dodge) => {
                // Dodge along movement rather than focus, so a fighter can circle its target.
                let direction = Dir2::new(actor.intents.movement()).unwrap_or(actor.facing.0);
                actor.state.begin(Action::Dodge { direction, tick: 0 });
                actor.buffer.clear();
            }
            None => {
                actor.buffer.age(profile.buffer);
                actor.state.update_guard(guarding, arms);
            }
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
    armory: Armory,
    profiles: Res<Assets<FighterProfile>>,
    mut movers: Query<Mover, With<Health>>,
) {
    let tick_seconds = f32::from(SIMULATION_HZ).recip();
    for mut mover in &mut movers {
        mover.position.begin_tick();
        if mover.hitstop.is_frozen() {
            continue;
        }
        let (Some(arms), Some(profile)) = (
            armory.get(mover.fighter),
            profiles.get(&mover.fighter.profile),
        ) else {
            continue;
        };

        let step = match mover.state.action() {
            action @ (Action::Ready | Action::Guard) => {
                let tracked = mover.intents.tracked(mover.lock);
                if let Some(heading) = tracked.or_else(|| mover.intents.heading()) {
                    let max_turn = profile.turn_speed.get().to_radians() * tick_seconds;
                    mover.facing.turn_toward(heading, max_turn);
                }
                let share = match arms.shield {
                    Some(shield) if action == Action::Guard => shield.guard.speed.get(),
                    _ => 1.0,
                };
                mover.intents.movement() * profile.speed.get() * share * tick_seconds
            }
            Action::Attack { .. } | Action::Bash { .. } => mover
                .state
                .swing(arms)
                .map_or(Vec2::ZERO, |(attack, tick)| {
                    mover.facing.0 * attack.step(tick)
                }),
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
    /// Caught the target winding up an attack it can be knocked out of.
    interrupts: bool,
    defense: Option<Defense>,
}

/// How a raised shield met a hit.
enum Defense {
    Block(Guard),
    Parry(Parry),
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
    stamina: &'static mut Stamina,
    hitstop: &'static mut Hitstop,
    knockback: &'static mut Knockback,
    buffer: &'static mut CommandBuffer,
}

/// Finds every hit before applying any, so fighters that strike on the same tick trade blows
/// instead of the first one in query order winning.
fn resolve_hits(
    armory: Armory,
    profiles: Res<Assets<FighterProfile>>,
    mut hits: Local<Vec<Hit>>,
    mut landed: MessageWriter<HitLanded>,
    mut combatants: Query<Combatant>,
) {
    for attacker in &combatants {
        let Some(arms) = armory.get(attacker.fighter) else {
            continue;
        };
        let Some((attack, Phase::Active(_))) = attacker.state.attack(arms) else {
            continue;
        };
        let strike = Strike {
            origin: attacker.position.get(),
            facing: attacker.facing.0,
            reach: attack.reach,
            half_arc: attack.half_arc,
        };
        let impact = attack.impact_after(attacker.state.travelled(strike.origin, strike.facing));
        for target in &combatants {
            let Some(profile) = profiles.get(&target.fighter.profile) else {
                continue;
            };
            if target.faction != attacker.faction
                && !attacker.state.has_struck(target.entity)
                && !target.state.is_invulnerable(profile)
                && strike.hits(target.position.get(), profile.radius.get())
            {
                let direction = (target.position.get() - strike.origin)
                    .try_normalize()
                    .unwrap_or(*strike.facing);
                let target_arms = armory.get(target.fighter);
                let defense = target_arms
                    .filter(|arms| target.state.is_blocking(*arms))
                    .and_then(|arms| arms.shield)
                    .filter(|shield| {
                        target.facing.0.angle_to(-direction).abs()
                            <= shield.guard.half_arc.radians()
                    })
                    .map(|shield| match shield.parry {
                        Some(parry) if target.state.is_parrying() => Defense::Parry(parry),
                        _ => Defense::Block(shield.guard),
                    });
                let winding_up = target_arms
                    .and_then(|arms| target.state.attack(arms))
                    .is_some_and(|(_, phase)| matches!(phase, Phase::Startup(_)));
                hits.push(Hit {
                    attacker: attacker.entity,
                    target: target.entity,
                    direction,
                    impact,
                    interrupts: impact.interrupts && winding_up,
                    defense,
                });
            }
        }
    }

    for hit in hits.drain(..) {
        let hitstop = match hit.defense {
            Some(Defense::Parry(parry)) => parry.hitstop,
            _ => hit.impact.hitstop,
        };
        if let Ok(mut attacker) = combatants.get_mut(hit.attacker) {
            attacker.state.record_strike(hit.target);
            if let Some(arms) = armory.get(attacker.fighter) {
                attacker.state.end_charge(arms);
            }
            attacker.hitstop.freeze(hitstop);
            // It may have been killed by a trade on this tick.
            if let Some(Defense::Parry(parry)) = hit.defense
                && !attacker.state.is_dead()
            {
                attacker.stagger(parry.stagger);
            }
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

        target.hitstop.freeze(hitstop);
        let outcome = match hit.defense {
            Some(Defense::Parry(_)) => {
                target.state.finish_parry();
                HitOutcome::Parried
            }
            Some(Defense::Block(guard)) => {
                if target
                    .stamina
                    .spend(hit.impact.damage.get() * guard.cost.get())
                {
                    target.stagger(guard.break_stagger);
                    HitOutcome::GuardBroken
                } else {
                    HitOutcome::Blocked
                }
            }
            None => {
                target.health.damage(hit.impact.damage);
                let lethal = target.health.is_depleted();
                let staggered =
                    target.poise.damage(hit.impact.poise, profile.poise) || hit.interrupts;
                if lethal {
                    target.state.begin(Action::Dead);
                    target.buffer.clear();
                } else if staggered {
                    target.stagger(hit.impact.stagger);
                }
                if lethal || staggered {
                    target
                        .knockback
                        .push(hit.direction, hit.impact.knockback.get());
                }
                HitOutcome::Struck { staggered, lethal }
            }
        };
        landed.write(HitLanded {
            attacker: hit.attacker,
            target: hit.target,
            impact: hit.impact,
            outcome,
        });
    }
}

impl CombatantItem<'_, '_> {
    fn stagger(&mut self, ticks: u16) {
        self.state.begin(Action::Stagger { remaining: ticks });
        self.buffer.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, fighter::tests::brawler, shield::tests::plank, weapon::tests::fists};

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
            let shield = app
                .world_mut()
                .resource_mut::<Assets<Shield>>()
                .add(plank());
            let mut spawn = |faction, x, facing| {
                app.world_mut()
                    .spawn((
                        Fighter {
                            profile: profile.clone(),
                            weapon: weapon.clone(),
                            shield: Some(shield.clone()),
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
                shield: None,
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
            self.intents_of(self.hero)
        }

        fn intents_of(&mut self, fighter: Entity) -> Mut<'_, Intents> {
            self.app.world_mut().get_mut(fighter).unwrap()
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

    impl Duel {
        fn guard(&mut self, fighter: Entity, held: bool) {
            self.app
                .world_mut()
                .get_mut::<Intents>(fighter)
                .unwrap()
                .guard(held);
        }

        fn is_staggered(&self, fighter: Entity) -> bool {
            matches!(
                self.get::<ActionState>(fighter).action(),
                Action::Stagger { .. }
            )
        }
    }

    #[test]
    fn blocking_trades_stamina_for_health() {
        let mut duel = Duel::new();
        duel.guard(duel.foe, true);
        // Outlast the parry window.
        duel.ticks(10);
        duel.request(duel.hero, Command::Light);
        duel.ticks(20);
        assert_eq!(duel.get::<Health>(duel.foe).fraction(), 1.0);
        // Ten damage at two stamina each, with none recovered behind the shield.
        assert_eq!(duel.get::<Stamina>(duel.foe).fraction(), 0.8);
        assert!(!duel.is_staggered(duel.hero));
    }

    #[test]
    fn guard_does_not_cover_the_back() {
        let mut duel = Duel::new();
        duel.app.world_mut().get_mut::<Facing>(duel.foe).unwrap().0 = Dir2::X;
        duel.guard(duel.foe, true);
        duel.request(duel.hero, Command::Light);
        duel.ticks(20);
        assert_eq!(duel.get::<Health>(duel.foe).fraction(), 0.9);
    }

    #[test]
    fn running_out_of_stamina_breaks_the_guard() {
        let mut duel = Duel::new();
        duel.guard(duel.foe, true);
        duel.ticks(10);
        duel.app
            .world_mut()
            .get_mut::<Stamina>(duel.foe)
            .unwrap()
            .spend(90.0);
        duel.request(duel.hero, Command::Light);
        duel.ticks(10);
        assert!(duel.is_staggered(duel.foe));
        assert_eq!(duel.get::<Health>(duel.foe).fraction(), 1.0);
    }

    #[test]
    fn a_tapped_guard_parries_and_staggers_the_attacker() {
        let mut duel = Duel::new();
        duel.request(duel.hero, Command::Heavy);
        duel.ticks(3);
        // Pressed and released between two ticks.
        duel.guard(duel.foe, true);
        duel.guard(duel.foe, false);
        duel.ticks(10);
        assert!(duel.is_staggered(duel.hero));
        assert_eq!(duel.get::<Health>(duel.foe).fraction(), 1.0);
        assert_eq!(duel.get::<Stamina>(duel.foe).fraction(), 1.0);
    }

    #[test]
    fn mashing_guard_does_not_reopen_the_parry_window() {
        let mut duel = Duel::new();
        for _ in 0..5 {
            duel.guard(duel.foe, true);
            duel.ticks(1);
            duel.guard(duel.foe, false);
            duel.ticks(1);
        }
        duel.request(duel.hero, Command::Light);
        duel.ticks(3);
        duel.guard(duel.foe, true);
        duel.ticks(5);
        assert!(!duel.is_staggered(duel.hero));
        assert_eq!(duel.get::<Stamina>(duel.foe).fraction(), 0.8);
    }

    #[test]
    fn bash_interrupts_a_wind_up_but_not_recovery() {
        // The foe's heavy is in startup for 6 ticks and active for 2. The bash lands 3 ticks in.
        for (head_start, interrupted) in [(1, true), (9, false)] {
            let mut duel = Duel::new();
            // Out of the foe's reach at first, so its own attack cannot land.
            duel.app.world_mut().get_mut::<Facing>(duel.foe).unwrap().0 = Dir2::Y;
            duel.intents_of(duel.foe).focus(Some(Dir2::Y));
            duel.request(duel.foe, Command::Heavy);
            duel.ticks(head_start);
            duel.guard(duel.hero, true);
            duel.request(duel.hero, Command::Light);
            duel.ticks(5);
            assert!(duel.get::<Health>(duel.foe).fraction() < 1.0);
            assert_eq!(duel.is_staggered(duel.foe), interrupted, "{head_start}");
        }
    }

    /// The foe swings its jab into the hero, who bashes 2 ticks later and is hit first.
    #[test]
    fn only_a_braced_bash_blocks_on_the_way_in() {
        for braced in [false, true] {
            let mut duel = Duel::new();
            for (_, shield) in duel
                .app
                .world_mut()
                .resource_mut::<Assets<Shield>>()
                .iter_mut()
            {
                shield.braced = braced;
            }
            duel.request(duel.foe, Command::Light);
            duel.ticks(2);
            duel.guard(duel.hero, true);
            duel.request(duel.hero, Command::Light);
            duel.ticks(20);
            let untouched = duel.get::<Health>(duel.hero).fraction() == 1.0;
            assert_eq!(untouched, braced);
            assert!(!braced || duel.get::<Health>(duel.foe).fraction() < 1.0);
        }
    }

    /// Has the hero charge a foe standing `gap` metres away, in an arena of the given size, and
    /// returns the share of health the foe lost and how far the hero got.
    fn charge(gap: f32, arena: f32) -> (f32, f32) {
        let mut duel = Duel::new();
        for (_, shield) in duel
            .app
            .world_mut()
            .resource_mut::<Assets<Shield>>()
            .iter_mut()
        {
            *shield = ron::from_str(
                "(
                    guard: (half_arc: 60.0, cost: 2.0, speed: 0.5, break_stagger: 40),
                    braced: true,
                    bash: (
                        startup: 3, active: 20, recovery: 10, dodge_from: 30,
                        lunge_from: 3, lunge: 6.0, reach: 1.0, half_arc: 45.0, stamina: 10.0,
                        impact: (damage: 50.0, poise: 1.0, hitstop: 2, knockback: 0.0,
                            stagger: 25),
                        momentum: Some((floor: 0.1, full_at: 6.0, interrupt_from: 3.0)),
                    ),
                )",
            )
            .unwrap();
        }
        *duel.app.world_mut().get_mut(duel.foe).unwrap() = Position::at(Vec2::new(gap, 0.0));
        duel.app.insert_resource(Arena { radius: arena });
        duel.guard(duel.hero, true);
        duel.request(duel.hero, Command::Light);
        duel.ticks(40);
        (
            1.0 - duel.get::<Health>(duel.foe).fraction(),
            duel.get::<Position>(duel.hero).get().x,
        )
    }

    #[test]
    fn a_charge_hits_harder_the_further_it_has_run_and_stops_there() {
        let (point_blank, shoved) = charge(1.2, 20.0);
        let (middling, _) = charge(4.0, 20.0);
        let (full, _) = charge(7.0, 20.0);
        assert!(point_blank < 0.06, "{point_blank}");
        assert!(shoved < 0.2, "{shoved}");
        assert!(middling > 2.0 * point_blank && full > 1.5 * middling);
        assert!(full > 0.4, "{full}");
    }

    #[test]
    fn attacks_cost_stamina_and_need_enough_of_it() {
        let mut duel = Duel::new();
        duel.request(duel.hero, Command::Light);
        duel.ticks(1);
        assert_eq!(duel.get::<Stamina>(duel.hero).fraction(), 0.9);

        let mut duel = Duel::new();
        duel.app
            .world_mut()
            .get_mut::<Stamina>(duel.hero)
            .unwrap()
            .spend(95.0);
        duel.request(duel.hero, Command::Light);
        duel.ticks(2);
        assert_eq!(duel.get::<ActionState>(duel.hero).action(), Action::Ready);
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
