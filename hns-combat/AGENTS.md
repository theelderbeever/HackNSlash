# hns-combat

Owns fighters, intents, moves, hit resolution and stagger. It does not know about input devices,
AI, rendering or audio.

- Players and NPCs obey the same rules for timing, hits, stagger and cancels. Make a fighter
  different through its data and components, not through `if player` branches.
- Accept fighter intents, such as move, dodge or light attack, without knowing what produced them.
- Each fighter has one explicit action state machine. Other systems request transitions; they do
  not change action state directly.
- Define moves as data: startup, active and recovery timing, cancel windows, follow-ups and hit
  effects. A new weapon should mostly be new data, not new systems.
- Keep tuning values such as timings, hitstop, knockback and input buffering in hot-reloadable
  assets, not in the application configuration. Parse them into validated types on load.
- Run all combat simulation on a fixed timestep.
- Test rules headlessly, without a window or renderer: cancel windows, buffering, hit resolution,
  stagger and backstab angles.
