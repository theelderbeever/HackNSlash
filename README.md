# Hack'N'Slash

Isometric ARPG with emphasis on combo driven combat.

## Run

```bash
cargo run
```

Add `-- --spectate` to watch two AI fighters instead of playing.

| Action | Controller       | Keyboard and mouse |
| ------ | ---------------- | ------------------ |
| Move   | Left stick       | WASD               |
| Face   | Right stick      | Cursor             |
| Light  | R1 / RB          | J or left click    |
| Heavy  | R2 / RT          | K or right click   |
| Dodge  | Cross / A        | Space              |

Movement never turns the player. Dodge follows the movement direction, or goes forward when standing
still.

## Tune

Files in `hns/assets` reload when saved, with the game running. Durations are in ticks, 60 to the
second. A file with a mistake is reported in the log and the previous version stays in use.

- `weapons/`: attack timing, combo links, reach, damage and hitstop
- `fighters/`: health, poise, speed and dodge
- `brains/`: attack patterns, rest between them and how often to dodge

Window, camera and arena settings are in `hns/hns.toml`.
