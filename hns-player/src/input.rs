use bevy::{input::mouse::AccumulatedMouseMotion, prelude::*, window::PrimaryWindow};
use hns_combat::{Command, Facing, Intents, Lock, Position};

use crate::{
    IsometricCamera,
    camera::{ground_point, to_ground},
};

/// Stick travel ignored around the centre.
const STICK_DEADZONE: f32 = 0.2;

/// Right stick travel that aims away from a lock. High enough that clicking the stick does not.
const OVERRIDE_TILT: f32 = 0.5;
const PAD_GUARD: GamepadButton = GamepadButton::LeftTrigger;
const KEY_GUARD: KeyCode = KeyCode::ShiftLeft;
const PAD_LOCK: GamepadButton = GamepadButton::RightThumb;
const MOUSE_LOCK: MouseButton = MouseButton::Middle;

/// Puts a fighter under the local player's control.
#[derive(Component, Debug)]
pub struct PlayerControlled;

const PAD: [(GamepadButton, Command); 3] = [
    (GamepadButton::RightTrigger, Command::Light),
    (GamepadButton::RightTrigger2, Command::Heavy),
    (GamepadButton::South, Command::Dodge),
];
/// Where gilrs reports the triggers of a pad missing from its mapping database.
const UNMAPPED_TRIGGERS: [(GamepadAxis, GamepadButton); 2] = [
    (GamepadAxis::LeftZ, GamepadButton::LeftTrigger2),
    (GamepadAxis::RightZ, GamepadButton::RightTrigger2),
];
const KEYS: [(KeyCode, Command); 3] = [
    (KeyCode::KeyJ, Command::Light),
    (KeyCode::KeyK, Command::Heavy),
    (KeyCode::Space, Command::Dodge),
];
const MOUSE: [(MouseButton, Command); 2] = [
    (MouseButton::Left, Command::Light),
    (MouseButton::Right, Command::Heavy),
];
const MOVEMENT: [(KeyCode, Vec2); 4] = [
    (KeyCode::KeyW, Vec2::Y),
    (KeyCode::KeyS, Vec2::NEG_Y),
    (KeyCode::KeyA, Vec2::NEG_X),
    (KeyCode::KeyD, Vec2::X),
];

/// The device in use. Only one steers at a time, so a resting mouse cannot fight the right stick.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Device {
    Gamepad,
    KeyboardAndMouse,
}

fn tilted(stick: Vec2) -> Option<Vec2> {
    (stick.length() > STICK_DEADZONE).then_some(stick)
}

/// Presses the trigger buttons of pads that only report their triggers as axes.
///
/// Must run after Bevy's `InputSystems`, which clears the previous frame's presses. Mapped pads
/// never report these axes, so they are left alone.
pub(crate) fn press_unmapped_triggers(mut gamepads: Query<(&mut Gamepad, &GamepadSettings)>) {
    for (mut pad, settings) in &mut gamepads {
        for (axis, button) in UNMAPPED_TRIGGERS {
            let Some(travel) = pad.get(axis) else {
                continue;
            };
            // A released trigger rests at -1 as an axis, but at 0 as a button.
            let travel = f32::midpoint(travel, 1.0);
            let thresholds = settings.get_button_settings(button);
            if travel >= thresholds.press_threshold() {
                pad.digital_mut().press(button);
            } else if travel <= thresholds.release_threshold() {
                pad.digital_mut().release(button);
            }
        }
    }
}

/// Switches to whichever device was touched last.
pub(crate) fn detect_device(
    mut device: ResMut<Device>,
    gamepads: Query<&Gamepad>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
) {
    let pad_used = gamepads.iter().any(|pad| {
        tilted(pad.left_stick()).is_some()
            || tilted(pad.right_stick()).is_some()
            || pad.get_just_pressed().next().is_some()
    });
    let desk_used = keys.get_just_pressed().next().is_some()
        || mouse.get_just_pressed().next().is_some()
        || motion.delta != Vec2::ZERO;
    let used = match (pad_used, desk_used) {
        (true, _) => Device::Gamepad,
        (false, true) => Device::KeyboardAndMouse,
        (false, false) => return,
    };
    device.set_if_neq(used);
}

/// Runs every frame before the fixed loop, so presses between ticks still reach the simulation.
pub(crate) fn read(
    device: Res<Device>,
    gamepads: Query<&Gamepad>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    cameras: Query<(&Camera, &GlobalTransform), With<IsometricCamera>>,
    mut players: Query<(&mut Intents, &Position, &Facing, &Lock), With<PlayerControlled>>,
    mut overriding: Local<Option<Dir2>>,
) {
    let movement = match *device {
        Device::Gamepad => gamepads
            .iter()
            .find_map(|pad| tilted(pad.left_stick()))
            .unwrap_or(Vec2::ZERO),
        Device::KeyboardAndMouse => MOVEMENT
            .iter()
            .filter(|(key, _)| keys.pressed(*key))
            .map(|(_, direction)| direction)
            .sum::<Vec2>()
            .normalize_or_zero(),
    };

    let pressed = |command: Command| {
        PAD.iter().any(|(button, bound)| {
            *bound == command && gamepads.iter().any(|pad| pad.just_pressed(*button))
        }) || KEYS
            .iter()
            .any(|(key, bound)| *bound == command && keys.just_pressed(*key))
            || MOUSE
                .iter()
                .any(|(button, bound)| *bound == command && mouse.just_pressed(*button))
    };
    let command = [Command::Dodge, Command::Heavy, Command::Light]
        .into_iter()
        .find(|command| pressed(*command));

    // A press released within one frame is no longer `pressed`, but still has to count.
    let guard = keys.pressed(KEY_GUARD)
        || keys.just_pressed(KEY_GUARD)
        || gamepads
            .iter()
            .any(|pad| pad.pressed(PAD_GUARD) || pad.just_pressed(PAD_GUARD));
    let toggle_lock =
        mouse.just_pressed(MOUSE_LOCK) || gamepads.iter().any(|pad| pad.just_pressed(PAD_LOCK));

    let stick = gamepads.iter().find_map(|pad| tilted(pad.right_stick()));
    let cursor = || {
        let cursor = windows.single().ok()?.cursor_position()?;
        let (camera, transform) = cameras.single().ok()?;
        ground_point(camera.viewport_to_world(transform, cursor).ok()?)
    };

    for (mut intents, position, facing, lock) in &mut players {
        let locked = lock.target().is_some();
        let look = match *device {
            Device::Gamepad => stick
                .filter(|stick| !locked || stick.length() > OVERRIDE_TILT)
                .map(to_ground),
            // The cursor always points somewhere, so it cannot signal an override.
            Device::KeyboardAndMouse if locked => None,
            Device::KeyboardAndMouse => cursor().map(|point| point - position.get()),
        };
        let focus = look.and_then(|look| Dir2::new(look).ok());
        if locked {
            // No focus leaves the fighter tracking its target.
            intents.focus(focus);
            if focus.is_none()
                && let Some(direction) = *overriding
            {
                intents.retarget(direction);
            }
            *overriding = focus;
        } else {
            // With nothing to look at, hold the current facing instead of turning with movement.
            intents.focus(Some(focus.unwrap_or(facing.0)));
            *overriding = None;
        }
        if toggle_lock {
            intents.toggle_lock();
        }
        intents.steer(to_ground(movement));
        intents.guard(guard);
        if let Some(command) = command {
            intents.request(command);
        }
    }
}

#[cfg(test)]
mod tests {
    use hns_combat::{Arena, CombatPlugin, Faction, Fighter, FighterProfile};

    use super::*;

    /// A player facing `Dir2::X`, with one gamepad connected.
    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<AccumulatedMouseMotion>()
            .insert_resource(Device::KeyboardAndMouse)
            .add_systems(
                Update,
                (press_unmapped_triggers, detect_device, read).chain(),
            );
        app.world_mut().spawn(Gamepad::default());
        app.world_mut().spawn((
            PlayerControlled,
            Intents::none(),
            Position::at(Vec2::ZERO),
            Facing(Dir2::X),
            Fighter {
                profile: Handle::default(),
                weapon: Handle::default(),
                shield: None,
            },
        ));
        app
    }

    fn tilt(app: &mut App, axis: GamepadAxis, value: f32) {
        let mut pads = app.world_mut().query::<&mut Gamepad>();
        let mut pad = pads.single_mut(app.world_mut()).unwrap();
        pad.analog_mut().set(axis, value);
    }

    fn intents(app: &mut App) -> Intents {
        app.update();
        let mut intents = app.world_mut().query::<&Intents>();
        intents.single(app.world()).unwrap().clone()
    }

    #[test]
    fn left_stick_moves_without_turning() {
        let mut app = app();
        tilt(&mut app, GamepadAxis::LeftStickY, 1.0);
        let intents = intents(&mut app);
        assert!(intents.movement().distance(to_ground(Vec2::Y)) < 1e-5);
        assert_eq!(intents.heading(), Some(Dir2::X));
    }

    #[test]
    fn right_stick_turns_without_moving() {
        let mut app = app();
        tilt(&mut app, GamepadAxis::RightStickX, 1.0);
        let intents = intents(&mut app);
        assert_eq!(intents.movement(), Vec2::ZERO);
        assert!(intents.heading().unwrap().dot(to_ground(Vec2::X)) > 0.999);
    }

    #[test]
    fn unmapped_trigger_presses_once_per_pull() {
        let mut app = app();
        let mut pull = |value| {
            tilt(&mut app, GamepadAxis::RightZ, value);
            app.update();
            let mut pads = app.world_mut().query::<&mut Gamepad>();
            let mut pad = pads.single_mut(app.world_mut()).unwrap();
            let pressed = pad.just_pressed(GamepadButton::RightTrigger2);
            // Bevy does this at the start of every frame.
            pad.digital_mut().clear();
            pressed
        };
        // Resting, half pulled, pulled, held, released, pulled again.
        let presses = [-1.0, 0.0, 1.0, 1.0, -1.0, 1.0].map(&mut pull);
        assert_eq!(presses, [false, false, true, false, false, true]);
    }

    /// A hero at the origin facing a foe, run by the real simulation.
    fn duel() -> (App, Entity, [Entity; 2]) {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), CombatPlugin))
            .insert_resource(Arena { radius: 20.0 })
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<AccumulatedMouseMotion>()
            .insert_resource(Device::Gamepad)
            .add_systems(PreUpdate, read);
        app.world_mut().spawn(Gamepad::default());
        let profile = ron::from_str::<FighterProfile>(include_str!(
            "../../hns/assets/fighters/hero.fighter.ron"
        ));
        let profile = app
            .world_mut()
            .resource_mut::<Assets<FighterProfile>>()
            .add(profile.unwrap());
        let mut spawn = |faction, at| {
            let fighter = Fighter {
                profile: profile.clone(),
                weapon: Handle::default(),
                shield: None,
            };
            app.world_mut()
                .spawn((fighter, faction, Position::at(at), Facing(Dir2::X)))
                .id()
        };
        let hero = spawn(Faction::Heroes, Vec2::ZERO);
        let foes = [Vec2::X * 5.0, to_ground(Vec2::Y) * 5.0].map(|at| spawn(Faction::Foes, at));
        app.world_mut().entity_mut(hero).insert(PlayerControlled);
        step(&mut app);
        (app, hero, foes)
    }

    /// One frame followed by one simulation tick.
    fn step(app: &mut App) {
        app.world_mut().run_schedule(PreUpdate);
        app.world_mut().run_schedule(FixedUpdate);
        let mut pads = app.world_mut().query::<&mut Gamepad>();
        let mut pad = pads.single_mut(app.world_mut()).unwrap();
        pad.digital_mut().reset_all();
    }

    fn click_stick(app: &mut App) {
        let mut pads = app.world_mut().query::<&mut Gamepad>();
        let mut pad = pads.single_mut(app.world_mut()).unwrap();
        pad.digital_mut().press(PAD_LOCK);
    }

    #[test]
    fn stick_click_locks_and_a_held_stick_moves_the_lock_on_release() {
        let (mut app, hero, [ahead, other]) = duel();
        let target = |app: &App| app.world().get::<Lock>(hero).unwrap().target();
        click_stick(&mut app);
        step(&mut app);
        assert_eq!(target(&app), Some(ahead));

        // Too slight to count as aiming away.
        tilt(&mut app, GamepadAxis::RightStickY, 0.3);
        step(&mut app);
        tilt(&mut app, GamepadAxis::RightStickY, 0.0);
        step(&mut app);
        assert_eq!(target(&app), Some(ahead));

        tilt(&mut app, GamepadAxis::RightStickY, 1.0);
        step(&mut app);
        assert_eq!(target(&app), Some(ahead));
        tilt(&mut app, GamepadAxis::RightStickY, 0.0);
        step(&mut app);
        assert_eq!(target(&app), Some(other));

        click_stick(&mut app);
        step(&mut app);
        assert_eq!(target(&app), None);
    }

    #[test]
    fn the_last_device_touched_takes_over() {
        let mut app = app();
        tilt(&mut app, GamepadAxis::LeftStickX, 1.0);
        app.update();
        assert_eq!(*app.world().resource::<Device>(), Device::Gamepad);
        tilt(&mut app, GamepadAxis::LeftStickX, 0.0);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyW);
        app.update();
        assert_eq!(*app.world().resource::<Device>(), Device::KeyboardAndMouse);
    }
}
