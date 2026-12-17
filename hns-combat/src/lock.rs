use bevy::{ecs::query::QueryData, prelude::*};

use crate::{
    ActionState, Facing, Faction, Fighter, FighterProfile, Health, Intents, Position,
    intent::LockRequest,
};

/// The enemy a fighter is tracking. Ask for changes with [`Intents::toggle_lock`] and
/// [`Intents::retarget`]; only combat changes it.
#[derive(Component, Debug)]
pub struct Lock(Option<Locked>);

#[derive(Debug, Clone, Copy)]
struct Locked {
    target: Entity,
    direction: Dir2,
}

impl Lock {
    pub(crate) fn none() -> Self {
        Self(None)
    }

    pub fn target(&self) -> Option<Entity> {
        self.0.map(|locked| locked.target)
    }

    /// The way to the target, as of the start of this tick.
    pub(crate) fn direction(&self) -> Option<Dir2> {
        self.0.map(|locked| locked.direction)
    }
}

pub(crate) struct Candidate {
    entity: Entity,
    faction: Faction,
    position: Vec2,
}

/// An enemy in lock range.
#[derive(Clone, Copy)]
struct Sighting {
    locked: Locked,
    distance: f32,
}

impl Sighting {
    fn angle_from(&self, heading: Dir2) -> f32 {
        heading.angle_to(*self.locked.direction).abs()
    }
}

#[derive(QueryData)]
#[query_data(mutable)]
pub(crate) struct Locker {
    fighter: &'static Fighter,
    faction: &'static Faction,
    position: &'static Position,
    facing: &'static Facing,
    state: &'static ActionState,
    intents: &'static mut Intents,
    lock: &'static mut Lock,
}

/// Applies lock requests, then lets go of targets that died or left range.
pub(crate) fn update_locks(
    profiles: Res<Assets<FighterProfile>>,
    mut candidates: Local<Vec<Candidate>>,
    fighters: Query<(Entity, &Faction, &Position, &ActionState), With<Health>>,
    mut lockers: Query<Locker, With<Health>>,
) {
    candidates.clear();
    candidates.extend(fighters.iter().filter(|(.., state)| !state.is_dead()).map(
        |(entity, faction, position, _)| Candidate {
            entity,
            faction: *faction,
            position: position.get(),
        },
    ));

    for locker in &mut lockers {
        let LockerItem {
            fighter,
            faction,
            position,
            facing,
            state,
            mut intents,
            mut lock,
        } = locker;
        let request = intents.take_lock_request();
        let held = lock.target();
        if request.is_none() && held.is_none() {
            continue;
        }
        let Some(profile) = profiles.get(&fighter.profile) else {
            continue;
        };

        let sightings = candidates
            .iter()
            .filter(|candidate| candidate.faction != *faction)
            .filter_map(|candidate| {
                let offset = candidate.position - position.get();
                Some(Sighting {
                    locked: Locked {
                        target: candidate.entity,
                        direction: Dir2::new(offset).unwrap_or(facing.0),
                    },
                    distance: offset.length(),
                })
                .filter(|sighting| sighting.distance <= profile.lock_range.get())
            });
        let most_aligned = |heading: Dir2, half_arc: f32| {
            sightings
                .clone()
                .filter(|sighting| sighting.angle_from(heading) <= half_arc)
                .min_by(|a, b| a.angle_from(heading).total_cmp(&b.angle_from(heading)))
        };
        // Dead targets are no longer candidates, but one that walked away still is.
        let keep = || {
            let target = held?;
            if candidates.iter().any(|other| other.entity == target) {
                sightings
                    .clone()
                    .find(|sighting| sighting.locked.target == target)
            } else {
                sightings
                    .clone()
                    .min_by(|a, b| a.distance.total_cmp(&b.distance))
            }
        };

        let next = match request {
            _ if state.is_dead() => None,
            Some(LockRequest::Toggle) if held.is_some() => None,
            Some(LockRequest::Toggle) => most_aligned(facing.0, std::f32::consts::PI),
            Some(LockRequest::Retarget(heading)) if held.is_some() => {
                most_aligned(heading, profile.aim.half_arc.radians()).or_else(keep)
            }
            Some(LockRequest::Retarget(_)) | None => keep(),
        };
        lock.0 = next.map(|sighting| sighting.locked);
        if held.is_some() && next.is_none() && !intents.is_focused() {
            // Until the controller reacts, hold still instead of turning with movement.
            intents.focus(Some(facing.0));
        }
    }
}
