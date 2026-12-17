use bevy::prelude::*;
use hns_combat::{Action, ActionState, Command, Faction, Health, Intents, Position};

use crate::{Brain, Temperament, brain::Combo};

pub(crate) fn decide(
    temperaments: Res<Assets<Temperament>>,
    mut brains: Query<(&mut Brain, &mut Intents, &ActionState, &Faction, &Position), With<Health>>,
    fighters: Query<(Entity, &ActionState, &Faction, &Position), With<Health>>,
) {
    for (mut brain, mut intents, state, faction, position) in &mut brains {
        let Some(temperament) = temperaments.get(&brain.temperament) else {
            continue;
        };
        let nearest = fighters
            .iter()
            .filter(|(_, other, other_faction, _)| *other_faction != faction && !other.is_dead())
            .map(|(entity, other, _, at)| (entity, other, at.get() - position.get()))
            .min_by(|(.., a), (.., b)| a.length_squared().total_cmp(&b.length_squared()));
        let Some((target, target_state, offset)) = nearest else {
            brain.combo = None;
            intents.steer(Vec2::ZERO);
            intents.focus(None);
            continue;
        };
        let distance = offset.length();
        let toward = Dir2::new(offset).unwrap_or(Dir2::X);
        intents.focus(Some(toward));

        if let Some(evasion) = temperament.evasion
            && matches!(target_state.action(), Action::Attack { .. })
            && brain.should_evade(evasion, target, target_state.serial(), distance)
            && state.action() == Action::Ready
        {
            brain.combo = None;
            intents.steer(-toward.as_vec2());
            intents.request(Command::Dodge);
            continue;
        }

        if let Some(combo) = brain.combo {
            intents.steer(Vec2::ZERO);
            let pattern = temperament.pattern(brain.pattern);
            match (state.action(), state.serial() == combo.serial) {
                // Still waiting for this step to be accepted.
                (Action::Ready | Action::Attack { .. }, true) => {
                    if let Some(command) = pattern.get(combo.step) {
                        intents.request(*command);
                    }
                }
                // The step began, so line up the next one.
                (Action::Attack { .. }, false) => {
                    let step = combo.step + 1;
                    brain.combo = Some(Combo {
                        step,
                        serial: state.serial(),
                    });
                    if let Some(command) = pattern.get(step) {
                        intents.request(*command);
                    }
                }
                // Finished, or interrupted by a hit.
                _ => brain.finish_combo(temperament.rest),
            }
            continue;
        }

        brain.rest = brain.rest.saturating_sub(1);
        if distance > temperament.engage_range.get() {
            intents.steer(*toward);
        } else if brain.rest > 0 {
            intents.steer(toward.perp() * temperament.circle_speed.get());
        } else if state.action() == Action::Ready {
            intents.steer(Vec2::ZERO);
            intents.request(temperament.pattern(brain.pattern)[0]);
            brain.combo = Some(Combo {
                step: 0,
                serial: state.serial(),
            });
        }
    }
}
