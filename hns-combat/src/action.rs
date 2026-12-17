use bevy::prelude::*;

use crate::{Arms, Command, FighterProfile, Move, MoveId, Parry, Phase};

/// The one thing a fighter is doing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Ready,
    Attack {
        id: MoveId,
        tick: u16,
    },
    /// Shield raised.
    Guard,
    /// The shield's own attack, whether a bash or a bull rush.
    Bash {
        tick: u16,
    },
    Dodge {
        direction: Dir2,
        tick: u16,
    },
    Stagger {
        remaining: u16,
    },
    Dead,
}

/// A fighter's action state machine. Readable everywhere; only combat changes it.
#[derive(Component, Debug)]
pub struct ActionState {
    action: Action,
    serial: u32,
    struck: Vec<Entity>,
    /// Where the current attack began.
    origin: Vec2,
    /// Ticks in which a raised guard still parries.
    parry_left: u16,
    /// Ticks until another press can open the parry window.
    parry_rest: u16,
}

/// A command the current action allows right now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Accepted {
    Attack(MoveId),
    Bash,
    Dodge,
}

impl ActionState {
    pub(crate) fn ready() -> Self {
        Self {
            action: Action::Ready,
            serial: 0,
            struck: Vec::new(),
            origin: Vec2::ZERO,
            parry_left: 0,
            parry_rest: 0,
        }
    }

    pub fn action(&self) -> Action {
        self.action
    }

    /// Changes whenever a new action begins, which tells apart two uses of the same move.
    pub fn serial(&self) -> u32 {
        self.serial
    }

    /// The attack in progress, with weapon or shield, and how far through it the fighter is.
    pub fn attack<'a>(&self, arms: Arms<'a>) -> Option<(&'a Move, Phase)> {
        let (attack, tick) = self.swing(arms)?;
        Some((attack, attack.phase(tick)))
    }

    pub(crate) fn swing<'a>(&self, arms: Arms<'a>) -> Option<(&'a Move, u16)> {
        match self.action {
            Action::Attack { id, tick } => Some((arms.weapon.get(id)?, tick)),
            Action::Bash { tick } => Some((&arms.shield?.bash, tick)),
            _ => None,
        }
    }

    pub fn is_attacking(&self) -> bool {
        matches!(self.action, Action::Attack { .. } | Action::Bash { .. })
    }

    /// Whether a raised shield is between the fighter and whatever it faces.
    pub(crate) fn is_blocking(&self, arms: Arms) -> bool {
        match self.action {
            Action::Guard => true,
            Action::Bash { .. } => {
                arms.shield.is_some_and(|shield| shield.braced)
                    && matches!(
                        self.attack(arms),
                        Some((_, Phase::Startup(_) | Phase::Active(_)))
                    )
            }
            _ => false,
        }
    }

    pub(crate) fn is_parrying(&self) -> bool {
        self.action == Action::Guard && self.parry_left > 0
    }

    /// Times a parry from now, unless the last attempt was too recent.
    pub(crate) fn open_parry(&mut self, parry: Parry) {
        if self.parry_rest == 0 {
            self.parry_left = parry.window.get();
            self.parry_rest = parry.cooldown;
        }
    }

    /// Ends a successful parry, allowing the next one straight away.
    pub(crate) fn finish_parry(&mut self) {
        self.parry_left = 0;
        self.parry_rest = 0;
    }

    /// Raises or lowers the shield if the current action allows it. A tapped guard stays up for
    /// the whole parry window.
    pub(crate) fn update_guard(&mut self, held: bool, arms: Arms) {
        let wanted = arms.shield.is_some() && (held || self.parry_left > 0);
        match self.action {
            Action::Guard if !wanted => self.begin(Action::Ready),
            Action::Ready if wanted => self.begin(Action::Guard),
            Action::Attack { .. } | Action::Bash { .. } if wanted && self.can_cancel(arms) => {
                self.begin(Action::Guard);
            }
            _ => {}
        }
    }

    fn can_cancel(&self, arms: Arms) -> bool {
        self.swing(arms)
            .is_some_and(|(attack, tick)| tick >= attack.dodge_from)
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

    /// Begins an attack from `origin`, which is where its momentum is measured from.
    pub(crate) fn begin_attack(&mut self, action: Action, origin: Vec2) {
        self.begin(action);
        self.origin = origin;
    }

    /// Metres gained along `facing` since the current attack began.
    pub(crate) fn travelled(&self, position: Vec2, facing: Dir2) -> f32 {
        (position - self.origin).dot(*facing)
    }

    /// Skips a charge to its recovery once it has hit something.
    pub(crate) fn end_charge(&mut self, arms: Arms) {
        let Some((attack, _)) = self.swing(arms) else {
            return;
        };
        if attack.momentum.is_none() {
            return;
        }
        let recovery_from = attack.startup + attack.active.get();
        if let Action::Attack { tick, .. } | Action::Bash { tick } = &mut self.action {
            *tick = recovery_from;
        }
    }

    /// Moves the current action on by one tick, returning to ready when it finishes.
    pub(crate) fn advance(&mut self, arms: Arms, profile: &FighterProfile) {
        self.parry_left = self.parry_left.saturating_sub(1);
        self.parry_rest = self.parry_rest.saturating_sub(1);
        let finished = match &mut self.action {
            Action::Ready | Action::Guard | Action::Dead => false,
            Action::Attack { id, tick } => {
                *tick += 1;
                arms.weapon
                    .get(*id)
                    .is_none_or(|attack| *tick >= attack.duration())
            }
            Action::Bash { tick } => {
                *tick += 1;
                arms.shield
                    .is_none_or(|shield| *tick >= shield.bash.duration())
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

    /// `guarding` is whether guard is held, which turns a light attack into a bash.
    pub(crate) fn accept(&self, command: Command, guarding: bool, arms: Arms) -> Option<Accepted> {
        match (self.action, command) {
            (Action::Ready | Action::Guard, Command::Dodge) => Some(Accepted::Dodge),
            (Action::Ready | Action::Guard, Command::Light)
                if guarding && arms.shield.is_some() =>
            {
                Some(Accepted::Bash)
            }
            (Action::Ready | Action::Guard, _) => arms.weapon.opener(command).map(Accepted::Attack),
            (Action::Attack { .. } | Action::Bash { .. }, Command::Dodge) => {
                self.can_cancel(arms).then_some(Accepted::Dodge)
            }
            (Action::Attack { .. } | Action::Bash { .. }, _) => {
                let (attack, tick) = self.swing(arms)?;
                attack.follow_up(command, tick).map(Accepted::Attack)
            }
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
    use crate::{Weapon, fighter::tests::brawler, weapon::tests::fists};

    fn unshielded(weapon: &Weapon) -> Arms<'_> {
        Arms {
            weapon,
            shield: None,
        }
    }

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
                state
                    .accept(Command::Light, false, unshielded(&weapon))
                    .is_some(),
                allowed,
                "tick {tick}"
            );
        }
    }

    #[test]
    fn dodge_cancels_only_late_in_the_attack() {
        let (early, weapon) = jabbing_at(8);
        assert_eq!(
            early.accept(Command::Dodge, false, unshielded(&weapon)),
            None
        );
        let (late, weapon) = jabbing_at(9);
        assert_eq!(
            late.accept(Command::Dodge, false, unshielded(&weapon)),
            Some(Accepted::Dodge)
        );
    }

    #[test]
    fn stagger_blocks_commands_until_it_ends() {
        let (weapon, profile) = (fists(), brawler());
        let mut state = ActionState::ready();
        state.begin(Action::Stagger { remaining: 2 });
        state.advance(unshielded(&weapon), &profile);
        assert_eq!(
            state.accept(Command::Dodge, false, unshielded(&weapon)),
            None
        );
        state.advance(unshielded(&weapon), &profile);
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
