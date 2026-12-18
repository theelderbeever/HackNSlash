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
| Lock   | R3 / RS click    | Middle click       |
| Light  | R1 / RB          | J or left click    |
| Heavy  | R2 / RT          | K or right click   |
| Guard  | L1 / LB          | Left Shift         |
| Shield | D-pad left/right | 1 and 2            |
| Dodge  | Cross / A        | Space              |

Movement never turns the player. Dodge follows the movement direction, or goes forward when standing
still.

Locking on tracks the enemy closest to where you face, marked with a red dot. Hold the right stick to
aim away; letting go locks the enemy you point at, or returns to the current one. With a mouse, the
lock replaces cursor aiming until you click again.

Holding guard blocks attacks from the front, at a cost in stamina. Guard just before a hit lands to
parry it, which staggers the attacker. Light while guarding is a shield bash, which interrupts an
enemy that is winding up. Attacks cost stamina as well, and it does not recover behind the shield.
Running out while blocking breaks your guard.

The small shield (left) is the one described above. The large shield (right) blocks for less stamina
over a wider angle, but is slower to walk with and cannot parry. Its bash is a bull rush: a sprint
that blocks from the front, gathers speed and hits harder the more ground it has covered. Up close it
does almost nothing. It stops at whatever it hits, and leaves you open if it misses.

## Tune

Files in `hns/assets` reload when saved, with the game running. Durations are in ticks, 60 to the
second. A file with a mistake is reported in the log and the previous version stays in use.

- `weapons/`: attack timing, combo links, reach, damage, hitstop and stamina cost
- `shields/`: block cost and angle, parry timing and the bash
- `fighters/`: health, poise, stamina, speed, dodge and lock range
- `brains/`: attack patterns, rest between them and how often to dodge

Window, camera and arena settings are in `hns/hns.toml`, along with `pace`, the speed of the whole
game. Override it for one run with `HNS_SIMULATION__PACE=0.8 cargo run`.
