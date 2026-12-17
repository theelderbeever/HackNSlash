use bevy::prelude::*;
use serde::Deserialize;

use crate::Lock;

/// A discrete thing a fighter can ask to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Command {
    Light,
    Heavy,
    Dodge,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum LockRequest {
    Toggle,
    Retarget(Dir2),
}

/// What a fighter wants to do. The only way for player input or AI to affect combat.
///
/// Movement, focus and guard hold until changed. Commands, guard presses and lock changes are kept until the next
/// simulation tick takes them, so a press between ticks is never lost.
///
/// ```
/// use bevy::math::Vec2;
/// use hns_combat::{Command, Intents};
///
/// let mut intents = Intents::none();
/// intents.steer(Vec2::new(3.0, 4.0));
/// intents.request(Command::Light);
///
/// assert_eq!(intents.movement(), Vec2::new(0.6, 0.8));
/// ```
#[derive(Component, Debug, Clone)]
pub struct Intents {
    movement: Vec2,
    focus: Option<Dir2>,
    command: Option<Command>,
    lock: Option<LockRequest>,
    guard: bool,
    guard_pressed: bool,
}

impl Intents {
    pub fn none() -> Self {
        Self {
            movement: Vec2::ZERO,
            focus: None,
            command: None,
            lock: None,
            guard: false,
            guard_pressed: false,
        }
    }

    /// Sets the movement direction. Lengths above one are clamped; below one is a slower walk.
    pub fn steer(&mut self, movement: Vec2) {
        self.movement = movement.clamp_length_max(1.0);
    }

    /// Keeps the fighter facing one way while it moves another. `None` faces the
    /// [`Lock`] target, or the movement without one.
    pub fn focus(&mut self, direction: Option<Dir2>) {
        self.focus = direction;
    }

    /// Asks for a command, replacing any that has not been taken yet.
    pub fn request(&mut self, command: Command) {
        self.command = Some(command);
    }

    /// Raises or lowers the guard. Raising it is also what times a parry, so a quick tap counts
    /// even if it ends before the next tick.
    pub fn guard(&mut self, held: bool) {
        self.guard_pressed |= held && !self.guard;
        self.guard = held;
    }

    /// Locks on to the enemy closest to the way the fighter faces, or releases the current lock.
    pub fn toggle_lock(&mut self) {
        self.lock = Some(LockRequest::Toggle);
    }

    /// Moves an existing lock to the enemy in `direction`. Keeps the current one if there is none.
    pub fn retarget(&mut self, direction: Dir2) {
        // A toggle the simulation has not seen yet matters more.
        self.lock.get_or_insert(LockRequest::Retarget(direction));
    }

    pub fn movement(&self) -> Vec2 {
        self.movement
    }

    /// The direction the fighter wants to face, if it has a preference. Ignores any lock.
    pub fn heading(&self) -> Option<Dir2> {
        self.focus.or_else(|| Dir2::new(self.movement).ok())
    }

    pub(crate) fn is_focused(&self) -> bool {
        self.focus.is_some()
    }

    /// The direction of the lock target, unless an explicit focus overrides it.
    pub(crate) fn tracked(&self, lock: &Lock) -> Option<Dir2> {
        if self.is_focused() {
            None
        } else {
            lock.direction()
        }
    }

    pub(crate) fn is_guarding(&self) -> bool {
        self.guard
    }

    pub(crate) fn take_guard_press(&mut self) -> bool {
        std::mem::take(&mut self.guard_pressed)
    }

    pub(crate) fn take_lock_request(&mut self) -> Option<LockRequest> {
        self.lock.take()
    }

    pub(crate) fn take_command(&mut self) -> Option<Command> {
        self.command.take()
    }
}

/// Holds an early command until the fighter can act on it or it goes stale.
#[derive(Component, Debug)]
pub(crate) struct CommandBuffer(Option<Buffered>);

#[derive(Debug, Clone, Copy)]
struct Buffered {
    command: Command,
    age: u16,
}

impl CommandBuffer {
    pub(crate) fn empty() -> Self {
        Self(None)
    }

    pub(crate) fn push(&mut self, command: Command) {
        self.0 = Some(Buffered { command, age: 0 });
    }

    pub(crate) fn peek(&self) -> Option<Command> {
        self.0.map(|buffered| buffered.command)
    }

    pub(crate) fn clear(&mut self) {
        self.0 = None;
    }

    pub(crate) fn age(&mut self, lifetime: u16) {
        self.0 = self.0.and_then(|buffered| {
            let age = buffered.age + 1;
            (age <= lifetime).then_some(Buffered { age, ..buffered })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffered_command_expires_after_its_lifetime() {
        let mut buffer = CommandBuffer::empty();
        buffer.push(Command::Heavy);
        buffer.age(2);
        buffer.age(2);
        assert_eq!(buffer.peek(), Some(Command::Heavy));
        buffer.age(2);
        assert_eq!(buffer.peek(), None);
    }
}
