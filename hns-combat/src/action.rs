use bevy::prelude::*;

use crate::{Command, FighterProfile, Move, MoveId, Phase, Weapon};

/// The one thing a fighter is doing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Ready,
    Attack { id: MoveId, tick: u16 },
    Dodge { direction: Dir2, tick: u16 },
    Stagger { remaining: u16 },
    Dead,
}

/// A fighter's action state machine. Readable everywhere; only combat changes it.
#[derive(Component, Debug)]
pub struct ActionState {
    action: Action,
    serial: u32,
    struck: Vec<Entity>,
}

/// A command the current action allows right now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Accepted {
    Attack(MoveId),
    Dodge,
}

impl ActionState {
    pub(crate) fn ready() -> Self {
        Self {
            action: Action::Ready,
            serial: 0,
            struck: Vec::new(),
        }
    }

    pub fn action(&self) -> Action {
        self.action
    }

    /// Changes whenever a new action begins, which tells apart two uses of the same move.
    pub fn serial(&self) -> u32 {
        self.serial
    }

    /// The attack in progress and how far through it the fighter is.
    pub fn attack<'w>(&self, weapon: &'w Weapon) -> Option<(&'w Move, Phase)> {
        match self.action {
            Action::Attack { id, tick } => {
                weapon.get(id).map(|attack| (attack, attack.phase(tick)))
            }
            _ => None,
        }
    }

    pub fn is_dead(&self) -> bool {
        self.action == Action::Dead
    }

    pub fn is_invulnerable(&self, profile: &FighterProfile) -> bool {
        match self.action {
            Action::Dodge { tick, .. } => profile.dodge.invulnerable.contains(tick),
            Action::Dead => true,
            _ => false,
        }
    }

    pub(crate) fn begin(&mut self, action: Action) {
        self.action = action;
        self.serial = self.serial.wrapping_add(1);
        self.struck.clear();
    }

    /// Moves the current action on by one tick, returning to ready when it finishes.
    pub(crate) fn advance(&mut self, weapon: &Weapon, profile: &FighterProfile) {
        let finished = match &mut self.action {
            Action::Ready | Action::Dead => false,
            Action::Attack { id, tick } => {
                *tick += 1;
                weapon
                    .get(*id)
                    .is_none_or(|attack| *tick >= attack.duration())
            }
            Action::Dodge { tick, .. } => {
                *tick += 1;
                *tick >= profile.dodge.duration()
            }
            Action::Stagger { remaining } => {
                *remaining = remaining.saturating_sub(1);
                *remaining == 0
            }
        };
        if finished {
            self.begin(Action::Ready);
        }
    }

    pub(crate) fn accept(&self, command: Command, weapon: &Weapon) -> Option<Accepted> {
        match (self.action, command) {
            (Action::Ready, Command::Dodge) => Some(Accepted::Dodge),
            (Action::Ready, _) => weapon.opener(command).map(Accepted::Attack),
            (Action::Attack { id, tick }, Command::Dodge) => weapon
                .get(id)
                .is_some_and(|attack| tick >= attack.dodge_from)
                .then_some(Accepted::Dodge),
            (Action::Attack { id, tick }, _) => weapon
                .get(id)?
                .follow_up(command, tick)
                .map(Accepted::Attack),
            (Action::Dodge { .. } | Action::Stagger { .. } | Action::Dead, _) => None,
        }
    }

    pub(crate) fn has_struck(&self, target: Entity) -> bool {
        self.struck.contains(&target)
    }

    /// Records a hit so one swing cannot strike the same target twice.
    pub(crate) fn record_strike(&mut self, target: Entity) {
        self.struck.push(target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{fighter::tests::brawler, weapon::tests::fists};

    fn jabbing_at(tick: u16) -> (ActionState, Weapon) {
        let weapon = fists();
        let mut state = ActionState::ready();
        state.begin(Action::Attack {
            id: weapon.opener(Command::Light).unwrap(),
            tick,
        });
        (state, weapon)
    }

    #[test]
    fn follow_up_only_inside_the_cancel_window() {
        for (tick, allowed) in [(5, false), (6, true), (11, true), (12, false)] {
            let (state, weapon) = jabbing_at(tick);
            assert_eq!(
                state.accept(Command::Light, &weapon).is_some(),
                allowed,
                "tick {tick}"
            );
        }
    }

    #[test]
    fn dodge_cancels_only_late_in_the_attack() {
        let (early, weapon) = jabbing_at(8);
        assert_eq!(early.accept(Command::Dodge, &weapon), None);
        let (late, weapon) = jabbing_at(9);
        assert_eq!(late.accept(Command::Dodge, &weapon), Some(Accepted::Dodge));
    }

    #[test]
    fn stagger_blocks_commands_until_it_ends() {
        let (weapon, profile) = (fists(), brawler());
        let mut state = ActionState::ready();
        state.begin(Action::Stagger { remaining: 2 });
        state.advance(&weapon, &profile);
        assert_eq!(state.accept(Command::Dodge, &weapon), None);
        state.advance(&weapon, &profile);
        assert_eq!(state.action(), Action::Ready);
    }

    #[test]
    fn dodge_is_invulnerable_only_in_its_window() {
        let profile = brawler();
        for (tick, invulnerable) in [(0, false), (1, true), (7, true), (8, false)] {
            let mut state = ActionState::ready();
            state.begin(Action::Dodge {
                direction: Dir2::X,
                tick,
            });
            assert_eq!(state.is_invulnerable(&profile), invulnerable, "tick {tick}");
        }
    }
}
