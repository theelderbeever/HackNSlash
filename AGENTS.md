`hns` is an isometric action game built in Rust with Bevy. Read [DESIGN.md](DESIGN.md) before making
gameplay decisions. Before changing a crate, read its `AGENTS.md` if it has one.

## Game architecture

- Build entities by composition. Players and NPCs are assembled from the same small components
  and run through the same systems. Do not create parallel player and enemy versions.
- Separate intent from execution. Player input and AI both emit the same fighter intents, and
  nothing downstream knows which one produced them.
- Capture input so that presses between fixed simulation ticks are not lost.
- Simulation drives animation, effects, audio and camera. Presentation never decides when a hit
  lands or a cancel opens, so models can be replaced without changing combat.
- Package features as focused Bevy plugins that communicate through components and messages rather
  than reaching into each other's internals.

## Bevy

- Pin the Bevy version, and upgrade only as a deliberate, separate change.
- Bevy APIs change between releases. Check the docs and examples for the pinned version instead
  of relying on memory, and confirm that third-party plugins support it.
- Automated checks cannot judge game feel. Expose the relevant values for tuning and ask the user
  to playtest; do not claim that something feels good.

## Code principles

- Crates are named `hns-...` ie: `hns-core` and contain their domain components.
- Favor low overhead. Prefer borrows to ownership and avoid cloning
  or allocating on hot paths unless measurements justify it.
- Write straightforward, idiomatic Rust. Use `?` for propagation; use an explicit
  `match` on `Result` only when the error is actually handled.
- Put operations on one type in that type's `impl`; reserve free functions for
  genuinely cross-type helpers.
- Parse, don't validate. An invariant the code relies on — sortedness, a checked range,
  which of two lookalike byte strings this is — belongs in a newtype whose constructor is
  the only way to establish it, not in a comment re-checked at each use. Consider a `String`
  which cannot be empty, construct `NonEmptyString`. A newtype that removes no invariant is ceremony.
- Do not derive `Default` for a type whose empty or zero value carries a domain meaning.
- Do not derive both `Serialize/Deserialize` for a type which is not reversible.
  Derive only the intended variant.
- Prefer generic library seams over application-specific duplication, but do not add
  clever abstractions without a demonstrated need.
- Avoid magic values. Ask whether operational behavior belongs in
  `hns/src/lib.rs` and the generated configuration schema.
- Public interfaces should include useful doctests. Keep comments terse and focused on
  constraints or reasoning the code cannot express.
- Do not use `anyhow::Result` anywhere except `hns`. Library crates always return actionable error types.

## Crates

Crate boundaries should be based on domain as well as compilation boundaries.

- `hns` is the binary crate where the cli, figment configuration, and application wiring live. Top of the tree.
- `hns-core` defines the core functionality that is expected to be used throughout other crates. Bottom of the tree.
- `hns-combat` defines the combat rules shared by every fighter. Depends only on `hns-core`
  within the workspace.

Planned crates. Create each one when its first feature is built, with its own `AGENTS.md` if it has
rules that apply only there:

- `hns-player` turns controller and keyboard input into fighter intents, and owns the camera.
- `hns-ai` handles NPC perception and decisions, and emits fighter intents. Stealth detection lives here.
- `hns-items` defines weapon sets, armor and how they modify a fighter.
- `hns-presentation` handles animation, effects and audio. It reads simulation state and never changes it.

`hns-player`, `hns-ai`, `hns-items` and `hns-presentation` may depend on `hns-combat`, but not on each other.

## Development Scripts

- Shell scripts for development work should be simple and direct. They do not need to handle every edgecase under the sun.
