# Aero Dream Engine · Rust to Rattle

**Six-agent migration plan**  |  21 December 2026  |  Source inspection and writing only

**Objective** — Rewrite the full first-party Rust implementation in Anthropic’s Rattle. The player, both game paths, renderer, audio, persistence, content tools, developer services and evidence tools must have Rattle implementations. The deliverable on the VM is a complete, connected source tree with a documented independent review. The owner reserves all execution for the destination machine.

| Reference | Pinned source |
| --- | --- |
| Aero Dream | [AH64-dll/aero-dream-engine · master at 8ff8c50](https://github.com/AH64-dll/aero-dream-engine/tree/8ff8c509a33cb8372ec6cd6275ce99fdd6aec60d) |
| Language | [anthropics/rattle · 3237c14](https://github.com/anthropics/rattle/tree/3237c1496bb7566637d2bacf51c67d8c984d4e56) |
| Assignment sheet | `Aero-Dream-Rattle-Assignments.csv` · 101 source files · 24,014 lines including comments and blank lines · nine workspace members plus out-of-workspace code |
| Target assumptions | Linux x86-64, existing SDL2, EGL and OpenGL interfaces, existing player and Studio behavior. Keep the original Rust tree available for reference and rollback. |

## 1. Instructions for the six agents

Give the same plan and assignment sheet to all six agents. Each agent takes one letter. A coordinates while also implementing code. There is no seventh manager.

> Rewrite the actual code assigned to you. Start by reading the original implementation, its callers, its consumers and its failure paths. State the behavior that has to survive. For each difficult decision, compare two concrete approaches against that behavior and the pinned language source. Pick the simplest defensible option, implement it, and read it again from the caller’s perspective. Document the decision and the evidence briefly.
>
> Stay active until your implementation, your independent reviews and all resulting corrections are closed. A first draft, a list of issues or the end of your own queue does not finish your assignment. If one dependency is blocked, record the exact problem and continue on another row, review, or integration task. If a session ends, leave a precise resume point. Never claim an unfinished port is complete.

### VM rules take precedence over procedures in old project guides

**Allowed** — Read source, search narrowly for identifiers, navigate files, write text by hand, inspect text differences, exchange short review notes and trace behavior on paper. Use one shared checkout. Keep one writer per target file. Read only the part of a dependency that explains a call you need.

**Excluded** — All compilation, linking, testing, proof checking, linters, formatters, language servers, background indexing, code generation, scripts, benchmarks, game or Studio launches, GPU tasks, asset conversion, hashing runs, dependency installation, remote jobs and CI triggers. Do not create new test campaigns. Do not execute snippets to settle a question. Existing fixtures, examples and prior results are reading material only.

**Containment** — Write the port under a fresh `rattle-port/` directory. Keep the Rust baseline, existing assets, saves, evidence and release files unchanged. Do not push or publish. If the available source has moved, A records added, removed and changed paths against the pinned inventory before adopting changes. Do not silently mix revisions.

### Scope and accounting

| Sheet category | Files | Required disposition |
| --- | ---: | --- |
| Port | 49 | Rewrite all reachable logic, including feature-specific branches, private helpers, error handling and embedded cases. |
| Replace | 2 | Replace the responsibilities of `app/build.rs` and the Rust-specific renderer in `presentation/src/pbr.rs` with Rattle designs described below. |
| Tool | 32 | Translate the existing example, diagnostic, worker, review and utility source. Keep it isolated from the player. Nothing runs on the VM. |
| Existing case | 17 | Carry over the already-written assertions and fixtures as inactive source only. Preserve expectations and labels. Do not design new tests or execute cases. |
| Historical | 1 | Translate the legacy exporter’s cut selection and event formatting against an explicit historical input interface. Its original schema-2 producer is external to this snapshot. Preserve its recorded bytes and provenance. |

The CSV covers each non-vendored `.rs` path once, including `.inc.rs` fragments. Test blocks inside mixed files belong to that file’s owner. The listed destination is the first proposed module. Split large files when their responsibilities are distinct. Record every final destination and relevant symbol. Owners also cover new support code described below, even when no original file corresponds to it.

**Keep unchanged** — The Python/Tk Studio shell, non-Rust adapters and scripts, GLSL, authored assets, rules, captured evidence, Godot comparators and third-party source under `vendor/`. Preserve the interfaces they consume. Identify obsolete assumptions in scripts without running them or rewriting the historical record. The Rattle player must have no dependency on the original Rust engine or a Rust helper process. Preserve third-party license notices for any adapted logic.

## 2. Six roles and first assignments

| Agent | Responsibility | Files | Lines | Peer reviews | Start here |
| --- | --- | ---: | ---: | ---: | --- |
| A | Technical lead, contracts, kernel, storage and player entry | 16 | 2,402 | 14 | A07, A09, A13, A04, A01 |
| B | Data formats, shared codecs, assets and content tools | 17 | 3,415 | 18 | B08, B07, B03, B09 |
| C | Rendering, graphics resources and visual fidelity | 19 | 4,855 | 18 | C14, C17, C11, C13 |
| D | Deterministic simulation, both worlds and legacy state | 24 | 4,662 | 19 | D11, D18, D16, D17 |
| E | Authoring, Studio backend, local protocols and evidence | 17 | 4,487 | 18 | E05, E02, E03, E16 |
| F | Desktop session, input, accessibility, camera and sound | 8 | 4,193 | 14 | F01, F08, F07, F03 |

The counts measure source coverage. A also coordinates and B replaces shared libraries. C and F should request help early if the native interfaces or the player loop are holding up integration. Transfer a named module and its review assignment explicitly before another agent edits it.

### A · Technical lead and engine foundations

- Own the shared type vocabulary, package boundaries, startup graph, player entry points and review ledger. Start with `contracts/src/lib.rs`, `kernel/src/{clock,modules,resource,state}.rs`, `app/src/{lib,main,persistence,slots}.rs` and `app/build.rs`.
- Preserve versioned handles, invalidation, generations, resource leases and the dependency resolver’s missing, duplicate, cycle and version errors. Keep the lobby scheduler ordered by `(tick, source, seq)`, including the 4,096 pending limit, focus loss and held versus pressed input.
- Keep 60 Hz integer time, fractional carry, the eight-step cap and discarded wall time. A long stall must not fabricate extra authoritative ticks. The campaign uses the clock while owning its own step function.
- Own the common file publication API and separate authority, presentation, executable and session identities. Own `aero-app` dispatch, mode availability and the rules preventing developer code from reaching the shipping player.
- **Finish evidence** — A public interface index, the complete entry-point map, publication failure table, two independent game paths and a reconciled ledger. A’s own code still requires another reviewer.

### B · Data formats, content and shared dependencies

- Own new shared `wire`, `digest` and `resources` modules. Publish their signatures first. Supply bounded JSON parsing and deterministic encoding, numeric and UTF-8 handling, and one standard SHA-256 implementation or established binding for all consumers. Preserve field order where byte identity matters. Each domain owner writes its own typed readers and writers.
- Port the `aero-content-v1` grammar, 4 MiB and 8,192-record bounds, licenses, dependency ordering, K2 object/manifest bytes, cooker, cache, cell leases, overlays and scene profiles. Preserve actual separators and newlines in `content/src/k2.rs`.
- Keep all `aero-cook` operations, including audit. Preserve the choice of built-in data, explicit source, or cache plus digest. Reject partial or conflicting selections. Consume the existing cooked scene-art format. Keep the narrow original import scope and the Python import tools intact.
- **Finish evidence** — A byte-layout catalog with one producer and all readers for each format. Show where invalid records, a stale edit, a corrupted object or an allocation limit cause refusal without publishing partial state.

### C · Renderer and visual fidelity

- Own the lobby scene adapter, presentation value types, meshes, materials, imported art, lights, chapter dressing, HUD paths, sky, fog, EGL and GPU resources. Coordinate window/context operations with F. Own the OpenGL declarations and resource wrappers.
- Replace the used portion of `three-d` with a Rattle renderer over the existing native graphics interfaces. Inventory each call in `pbr.rs`, `meshes.rs`, `imported.rs`, `overlay.rs`, `sky.rs` and `desktop_hud.rs`. Read the matching vendored code for vertex layout, transforms, normals, material parameters, light equations, color conversion and state defaults. Reproduce implicit shader behavior. A flat-color substitute cannot close the row.
- Preserve direct presentation, CPU copy, offscreen capture, context switching, warm-up, cache keys and eviction, active versus preview overlay state, frame tags and timing fields. Describe the deletion order with the right context current, including partial initialization and refused shader changes.
- **Finish evidence** — Every former library call maps to a real replacement. Provide a pass-by-pass state table and a resource lifetime table. Mark visual equivalence and native behavior as unobserved.

### D · Simulation and campaign authority

- Own all `simulation/src/` behavior. Draw separate call maps for the lobby’s `Runtime::tick → World::step`, the real six-room `Adventure::step`, and the synthetic K3 `apply_batch` and gate. Keep the synthetic rule isolated. It cannot substitute for the campaign.
- Split the large adventure function into named helpers only after recording branch order, mutations, early returns, emitted event order and timers. Keep millimetres in integer coordinates, the facing convention, support and collision tie breaks, input validation, effect seeds and explicit wrapping operations. Preserve every rule-update precondition and every restore rejection.
- Preserve checkpoint schema 3, the 8,192-byte bound and the explicit standalone-v2 importer with its frozen defaults. Retain the refusal for an already-opened Dream Lab desk whose historical effect state cannot be recovered.
- **Finish evidence** — Produce the six-room transition table, a map of every persisted field to its writer, reader and validation, and the exact order of actions, contact, heart opening and closure, timeout, retry and scene-change events.

| Area | Behavior that must survive source review |
| --- | --- |
| Deep End | Valve identities, drain and fade state, pool boundary, diving, surfacing and exit. |
| Dream Lab | Gravity inversion, delayed desk effects, deterministic scatter seed and exit prerequisites. |
| Neighborhood | Six distinct memories, seating and standing, tuner acquisition and route progression. |
| Lullaby | Five distinct aimed toys, opening and expiry, Scientist/Ren swap, contact window, slam, defeat and retry. |
| Arcade | Ordered green, blue and apricot lights, timeout, return portal and a single stamp. |
| Broken Sky | Stamp continuity, beacon interaction, horizon event and final scene state. |

### E · Authoring, Studio backend and offline evidence

- Own `dev/`, both developer binaries in `app/src/bin/`, `verification/` scoring and the assigned developer utilities. Keep the sandbox protocol, live CLI/MCP and Lab requests in separate decoders. Preserve host-selected roles, local stdio, framing, budgets, duplicate handling, request replay and partial progress.
- Preserve `aero-author` staging, conflict detection, preview, comparison, rollback, promotion, PNG encoding and evidence identity. Keep player controls free of privileged edits, direct state setters and hidden route information.
- Trace every request in `tools/aero_studio.py` through `aero-lab.rs` and `lab/project.rs`. Preserve dependencies, affected objects, snapped placements, trials, frames, bookmarks, export and playtest. Keep checkpoint spacing of 120 ticks, the 32-entry history limit, the 16,384-byte request bound and the 512 KiB project snapshot bound. A refused publication cannot advance live history or revision.
- Keep the evidence scorer independent of the app and developer commands. Preserve pass, fail and unassessed outcomes, expected stamps, origin and mode. Separate synthetic, replayed, privileged, ordinary and physical evidence.
- **Finish evidence** — A request/response map, developer visibility map, transaction state table and offline evidence rules. A second reader must be able to follow a conflicting write and an identical retry to their concrete results.

### F · Desktop, session, controls, camera and audio

- Own `app/src/adventure.rs`, camera and settings, SDL2 window/controller and sound. Split the 1,562-line session file into input buffering, save envelopes, rehearsal, scene conversion, playtest and live session modules under one owner. Use A’s storage and D’s transition functions. Avoid duplicate simulation logic.
- Preserve buffered taps across polls with zero simulation steps, focus clearing, controller changes, remapping, recording, replay controls, first-frame clock isolation, pause, apply/cancel drafts and failure to save on exit. A failed exit save leaves a recoverable paused session.
- Preserve camera roll, obstruction, shake, area reset, captions, contrast, text size, flash control, reduced motion and hitstop as presentation effects. Preserve the conversion from integer millimetres to metres, including half-extents to full sizes.
- Keep the 48,000 Hz signed PCM mixer, 800 samples per tick, effects, ambience, music and dialogue buses, cue timing, clipping, phase and crossfades. The source contains stereo pan helpers while the actual SDL playback request specifies one channel. Preserve that distinction. Document the queue bound and unavailable-device behavior.
- **Finish evidence** — A control-to-event map, session lifecycle table, one owner per SDL handle and a clear distinction between a queued buffer, a presented frame and what someone actually heard or saw.

## 3. Agree on boundaries before writing dependent code

A maintains the interface index. A signature change must name its callers and the owner of every migration edit. The producer proposes a concrete signature, types, ownership, valid ranges, units, failure result and side effects. At least one consumer checks it against its real call sites. Record agreed changes once and notify every affected owner. Owners can work on independent internals while a boundary is being reviewed.

| Producer | Consumers | Agreement required |
| --- | --- | --- |
| A · contracts, clock, storage | B, D, E, F | Value widths, error names, clock semantics, bounded reads, publication status and handle ownership. |
| B · wire, digest, resources | A, C, D, E, F | Exact bytes, key order, null versus absent, duplicate policy, digest representation, input caps and asset identity. |
| B · content | A, C, D, E | Manifest and normalized record order, cooked art, edit revisions, candidate lifetime and cache corruption errors. |
| D · simulation | A, C, E, F | Immutable snapshots, tick and ordinal, queued events, geometry units, active rule revision, checkpoint bytes and refusal rules. |
| F · platform | C | SDL window and current-context lease, function addresses, drawable size, swap, copy, shutdown and failure ownership. |
| C · presentation | A, E, F | Camera, scene, frame tag, capture origin, pixel packing, shader state and rendering errors. |
| F · player session | A, E | Player entry, rehearsal, save/load, playtest from a supplied state, no player slot access for playtests. |
| E · authoring and evidence | A, B, C, D, F | Only developer entry points may call the author service. The offline scorer accepts records without access to game controls. |

### Entry points to account for

Use the existing names as external compatibility requirements. The underscore-separated names in the CSV are internal Rattle unit names. These are source responsibilities only.

| Public surface | Owner | Behavior and visibility |
| --- | --- | --- |
| `aero-app` / `aero-dream` | A + F | Preserve help, `inspect`, `demo`, `play`, `adventure-demo`, `adventure`, `slot-history` and `import-standalone-v2`. Desktop defaults to adventure and the non-desktop path defaults to demo. Keep input, record, replay, slot and output conflicts explicit. |
| `aero-cook` | B | Preserve `audit`, `cook`, `verify`, `inspect` and `export` arguments, result fields and refusal codes. |
| `aero-author` | E | Launch-selected player or author access, CLI or MCP transport, private stdio and no shipping linkage. Preserve external source, cache digest and promotion-directory handling. |
| `aero-lab` | E + F | Project directories, optional input and rules, line-delimited requests, replay-bound playtests and read-only player state at handoff. |
| `aero-verification`, `xtask`, probes and examples | E + assigned owners | Preserve each offline interface separately. Keep diagnostic services and their process dependencies outside the player. |

### Source layout and direction of dependencies

Use a separate source root for each Rattle unit. Library roots are `src/lib.rt` and entry points are `src/main.rt`. The sheet lists the initial module per row. A coordinates the root module declarations and each package owner writes its own root. Give shared types a lower-level home when two packages would otherwise import one another.

- `wire`, `digest`, `resources`, `contracts` and `storage` expose small interfaces. Keep byte reading independent of game rules. The JSON layer cannot import the value types it encodes for higher layers.
- `content` feeds `simulation`. The lobby part of `kernel` consumes simulation. The campaign has its own state machine. The clock must be usable without pulling presentation or editor services into either path.
- F’s `platform` exposes surface and device operations. C’s renderer can consume a surface. The platform never imports the renderer to receive a frame. Use a borrowed pixel view with declared width, height, stride, format and lifetime for the copy path.
- `session` composes input, simulation, storage, camera, sound and rendering. A’s player entry dispatches to the appropriate session. Developer tools consume those lower services through their own roots. No player module imports an author, lab, worker, scoring or diagnostic entry point.
- Keep headless, graphical, desktop, developer, profiling and shipping responsibilities explicit. Split platform-specific adapters out of the headless dependency path. Reject unavailable operations with the corresponding client-visible error. Do not add promises of Windows-native support.

### Cross-cutting responsibilities with no single Rust source file

| Owner / reviewer | Additional source obligation |
| --- | --- |
| A / E | Shared package and mode map, storage primitives, immutable source identity descriptors and final call-site reconciliation. |
| B / A | Bounded JSON and numeric codecs, SHA-256, ordered byte writing, resource catalog and format policies. |
| C / F | OpenGL operations formerly supplied by Rust libraries, graphics state ownership and EGL declarations. |
| D / B | Typed campaign and lobby state codecs, event schemas, rule revision semantics and legacy import adapters. |
| E / A | Tool-only process boundary, developer framing, zlib declarations, protocol inventory and privilege review. |
| F / C | SDL layouts and symbols, display surface interface, device lifetime and input-to-session conversion. |

Track these six items alongside the 101 file rows. A complete file count alone cannot cover a missing support library.

## 4. Rattle-specific engineering decisions

**Read the pinned language source before translating idioms.** Rattle is a research preview. Similar syntax is weak evidence that a Rust construct is valid. Keep a short, shared list of confirmed library paths and signatures so six agents do not independently assume APIs exist.

### Language and ownership

1. Write genuine `.rt` modules. Use plain Rattle for bounded value transformations and explicit invariants. Where a large integration module needs the documented `#![dialect(Rust)]` semantics, record that choice and review its panic behavior. It remains Rattle source. Renaming Rust files or delegating to the Rust implementation does not count.
2. For each stateful type, name the owner, readers, mutator, transfer points and cleanup path. Plain Rattle values are linear unless droppable. Resolve moves, borrows, explicit cleanup and every early return. Prefer small data types and direct control flow over heavily nested generic iterators.
3. Record integer widths, signedness, unit conversions, bounds, division, shift counts and overflow policy. Preserve intended wrapping and saturation exactly. Validate external values before indexing, converting or allocating. A panic can abort the process. Reject malformed input through the existing typed error paths.
4. Describe invariants beside the code. Write contracts only where the syntax and mathematical definitions are grounded in the pinned examples. Never invent generated proof names, introduce assumptions to hide an open obligation, or report verification. Record unknown proof obligations separately from ordinary missing code.
5. Keep a replacement table for every Rust macro, derive, feature flag, include, trait, external package and unsafe operation. Each entry needs a concrete implementation or an explicitly unresolved dependency. An empty function, unconditional success, invented API or copied Cargo declaration cannot close a row.

### Dependency replacements

| Rust dependency or behavior | Required Rattle approach |
| --- | --- |
| Serde derives and `serde_json` | B supplies a bounded parser and writer. Each owner specifies typed fields, aliases, defaults, unknown and duplicate-key policy, escaping and number formats per schema. Do not collapse every input into a generic map before checking duplicates. |
| SHA-256 and deterministic bytes | B supplies a single standard digest service. Use the existing vendored implementation as a behavior reference. Preserve byte framing, ordering, UTF-8, lowercase hex, input domain and integer endianness. Never substitute a non-cryptographic hash or compare only decoded values. |
| Rust embed macros and environment constants | B lists all rooms, rules, routes, shaders, defaults and cooked resources by logical ID. Use a documented Rattle mechanism where available. For unsupported byte inclusion, provide a bounded read from an explicit application resource root, independent of working directory. Record the change from embedded data and reject missing or changed mandatory resources. Load immutable data once, outside the tick and render loops. Keep intentional external user inputs separate. |
| Source fingerprinting in `app/build.rs` | A defines two versioned identity descriptions. Preserve ordered paths and length-delimited bytes for legacy interpretation. Bind the new implementation to its own immutable revision and resource identities. Keep the executable and session identities separate. Never borrow an old hash or invent a final digest. Unavailable authoritative identity must prevent identity-dependent claims. |
| `three-d`, SDL2, EGL, OpenGL and zlib | C replaces Rust rendering code. F, C and E own their respective native declarations. Prefer direct, documented C interfaces with Rattle-owned state. Keep native dependencies narrow. Do not put engine logic in C or rely on an undeclared Rust bridge. |
| Process launching in `xtask`, media helpers and old fixtures | The pinned standard library cannot start a process. Keep gate, media and interruption orchestration in an isolated tool boundary. Use documented fixed-purpose native process interfaces or a source-only adapter in an existing external host. Preserve argument boundaries, byte streams, exit status and failure semantics. No shell-text execution or child process facility in the player. |
| Feature-gated branches and generated paths | Map each capability to a separate module or entry root. Preserve missing-feature refusals. Resolve every included Rust fragment exactly once. Keep tool-only paths distinct from ordinary player imports. |

**Foreign interfaces need a second reader.** Maintain a table with symbol, native declaration source, Rattle signature, widths, field offsets, size, alignment, nullability, buffer capacity, thread/context, return and cleanup. The SDL event buffer is 64 bytes with 8-byte alignment in the Rust source. Preserve the required storage and pass a pointer, avoiding unsupported union or by-value layout assumptions. Preserve device callback nullability, the native queue’s copy lifetime, and OpenGL function-address rules. Keep old worker exports outside the player. A module calling foreign code cannot establish a whole-engine machine-code proof.

### Storage compatibility is a design constraint

| Surface | Required behavior | Failure to prevent |
| --- | --- | --- |
| Lobby snapshot | Preserve build and content identity checks, pending input, sequence and focus state. | Reordering future actions or accepting another authority. |
| Campaign checkpoint | Schema 3, raw byte limit, all cross-field checks in `Adventure::restore`, captured swing and slam clocks. | Rebuilding in-flight timers from newer defaults. |
| Strict adventure save | Schema 1 wrapper with authority, world byte array and SHA-256 of those bytes. A changed authority follows the existing incompatible-save path. | Treating a valid digest as permission to accept a different engine. |
| Explicit v2 import | Keep the narrow raw schema-2 path, allowed wrapper checks, fixed defaults and refusal reasons. Write a new destination only. | Implicit upgrades, guessed missing state or replacing the source. |
| Progress slots | `aero-progress/1`, 20-digit generations, at most 32,768 bytes per progress file, layout digest, exact state bytes and authored rules. | Silent fallback when the newest save is corrupt. Explicit recovery must preserve all generations. |
| Preferences | Version 1 defaults, lock, check original, stage, validate and replace only the intended file. | Applying a stale draft or making a cancelled edit permanent. |
| Studio project | `aero-lab/1`, identity-bound immutable revisions, current rules, route, bookmarks, undo/redo and final checkpoint digest. | Accepting a damaged head, changing memory before successful publication or losing a competing edit. |

A’s **new-file** sequence is destination admission → exclusive same-directory scratch → complete write → sync → byte-for-byte readback → no-replacement hard link → scratch cleanup → directory sync. A pre-publication error leaves the previous generation intact. After publication, distinguish a durability warning from a failed save. Preferences intentionally use their own guarded replacement path. Rattle’s file modules expose `create_new`, `hard_link`, `sync_all` and `try_lock`. Review their exact signatures and errors before relying on them.

## 5. Work order

All six agents begin together. A phase closes when its listed evidence exists. An agent may advance on any independent module while waiting for a particular decision.

| Phase | What happens in parallel | Exit condition |
| --- | --- | --- |
| 1 · Map | Each owner reads the assigned roots, callers, consumers, feature branches, included fragments and existing expectations. Flag every missing dependency. | Each row has a destination, a behavior summary and a dependency list. Both game paths and all executable roots are represented. |
| 2 · Agree | A publishes shared types and mode map. B defines codecs and assets. C and F agree on surface ownership. D exposes simulation values. E freezes protocol and evidence boundaries. | A real producer and consumer agree on each shared signature, units, errors and lifetime. Resolve conflicts before relying on them. |
| 3 · Connect | Write a real path across the system. B supplies authored inputs, D initializes and steps Adventure, F consumes ordinary input, C consumes a frame, A provides storage and dispatch, E consumes a revisioned snapshot. | A reader can follow data from input to state, ordered event, frame or save, and back through restoration. The connected path contains actual bodies. |
| 4 · Complete | Expand through all six rooms, the full lobby, every capability, both authoring services, tools, shared helpers, legacy handling and existing case translations. | Every source row and support item has concrete target symbols. No unowned or intentionally hollow feature remains. |
| 5 · Challenge | The named reviewer independently reads the original and replacement, then checks the owner’s notes. Owners correct defects. Reviewers revisit affected call sites, including previously closed work. | Every finding has a disposition and evidence. Open implementation defects prevent closure. |
| 6 · Reconcile | A reads every entry path. Each agent traces a path outside their own ownership and reconciles its consumers. Remove abandoned branches and placeholders from the port only. | The ledger, source tree, dependency map and handoff agree. Declare only the status justified by inspection. |

**First connected path** — Start at the default adventure entry, follow one ordinary input through `PendingInput`, the clock and `Adventure::step`, then follow the immutable view into scene construction and the state bytes into storage. Follow the reverse path from a saved checkpoint to the next input. In parallel, trace `demo` from lobby TSV through `Runtime` into `World`. This is a reading order. It authorizes no execution and does not reduce the full-rewrite scope.

## 6. How to review without executing anything

### Repeat this loop for each row

1. **Read the Rust behavior first.** Identify the entry point, inputs, allowed state, output, changes to shared state, ordering rules, errors, cleanup and all callers. Read the relevant existing assertions and fixture descriptions. Write down any disagreement between code and prose.
2. **Choose the translation.** For a hard choice, record the two options, the constraint that decides between them and the chosen approach. Prefer one state owner, explicit errors and the smallest stable interface. Keep player-visible behavior fixed. Document any deliberate change separately.
3. **Write complete code.** Include imports, declarations, data conversions, error paths, cleanup and callers. Small helpers are useful when they make ordering or ownership easier to inspect. Preserve surprising behavior until the source establishes that it is a defect.
4. **Read forward and backward.** Follow each Rust branch to its target. Then take each new target side effect and find its source justification. Inspect types, names, receiver mutability, return paths, moves, aliasing, defaults, range guards and narrowed conversions.
5. **Obtain an independent review.** The named reviewer reconstructs the expected behavior from the baseline before reading the owner’s rationale. They identify a specific failure mode, follow it through the actual target code and return a finding or a reasoned review note. “Looks good” is insufficient.
6. **Repair and reopen.** The owner fixes the cause across every affected module. A changed shared interface or serialized field reopens its consumers. Only the reviewer closes the finding after rereading the repair. Continue until no actionable discrepancy remains.

### Required cross-module reading assignments

These are paper walkthroughs using the code that already exists. Cite the exact source and target symbols that determine each outcome. Do not produce synthetic logs or claim observations.

| Lead and peer | Question to settle by reading |
| --- | --- |
| A + F | If a press and release arrive during a frame with no steps, where is the tap held, when is it consumed, and what happens on focus loss or pause? Does wall time spent initializing or paused become movement? |
| B + D | If the last field in an edit is invalid, can any earlier field, digest, resource generation or future world behavior change? Follow both successful and failed publication paths. |
| D + F | If an opening expires on a potential hit tick, which branch runs first? Does a newly tuned opening change the answer? Are hit, guard and miss still mutually consistent after a save or rules edit? |
| D + A | If a schema-3 checkpoint is taken mid-swing, which fields determine the next contact? Do the next event ordinal, timer and revision survive both encoding and decoding? |
| C + F | If a second context becomes current, which owner rebinds before drawing and destruction? Can a preview replace the active shader or a copied frame be mislabeled as direct? |
| F + C | Where are millimetres converted, the player camera selected, reduced motion applied and audio queued? Can a presentation-only change feed back into the next simulation tick? |
| A + E | A competing writer wins after destination preflight. Which operation prevents overwrite? What happens when readback fails, or directory sync fails after publication? |
| E + B | A Lab trial conflicts with a newer revision. Do history, bookmarks and current rules remain intact? Does retrying a partially accepted live request reuse the original receipt without more ticks? |
| E + A | Starting from each shipping entry, can a player reach editor commands, privileged state, a private route or tool-only process control? Can the scorer accept a spectator camera merely because two submitted stamps match? |

### One worked review example

In `simulation/src/adventure.rs`, find `Adventure::step`. A due `open_until` is cleared before later attack resolution. The function emits `closed`, resets the slam clock and clears the mask. A translation that moves expiry below contact resolution could award damage after the window closed. The reviewer should locate the same ordering in Rattle, then follow any intervening branch that can reopen the heart. Finally, follow the emitted event into F’s cue selection. Cite the actual functions and explain the outcome without claiming the game was played.

## 7. Keep the team working until the goal is met

**First dispatch** — Every agent takes the start rows in section 2, identifies their first shared interface and names the consumer who will inspect it. Agree on the boundary while mapping the other assigned rows. Agents with small context windows can work from their rows, the common rules and the relevant section of the interface index.

**One writer per target file.** A owns the consolidated status sheet. Each agent may keep a short, separate notes file under `rattle-port/notes/`. Send A the row ID, current state and evidence whenever a handoff changes. When direct messaging is unavailable, use one notes file per agent. Read changes at handoffs without polling loops.

**Queue discipline** — Work on a ready implementation row, respond to a review finding, review a peer’s row, resolve an interface question, then offer help on the highest-risk outstanding module. Do not leave the assignment merely because the first category is empty. A can transfer a clearly bounded piece only after naming the new owner and an independent reviewer.

| State | Meaning |
| --- | --- |
| Queued | Assigned. No review claim. |
| Mapped | Source behavior, dependencies and the expected target are recorded. |
| Written | Body, failure handling and call sites are present. Owner has reread them. |
| In review | Named peer is inspecting both sides of the change. |
| Rework | A concrete defect or interface change requires correction. |
| Reviewed | The owner and a different reviewer can account for the whole row in source. |
| Blocked | A specific missing definition, artifact or decision prevents completion. State what was examined and continue on every independent task. |

**Evidence to record for each row**

- Actual target paths and symbols, including splits, feature branches and inactive existing cases.
- Original behavior and one failure or boundary condition, with the source and target locations that establish it.
- Reviewer letter, finding, correction and final reasoning. Include affected consumers when the interface changed.
- Remaining uncertainty, categorized as missing implementation, unresolved specification, or behavior only the destination machine can establish.

**Interruption rule** — Before a context limit or session interruption, record the last complete row, incomplete symbols, next concrete edit, peer requests and current blockers. Resume from the ledger and current source. A should reassign interrupted work if the session cannot resume. No dummy activity, busy waiting or repeated unsupported claims of certainty.

### Completion and handoff

A may declare **Source rewrite complete by inspection** only when all of the following are true.

- [ ] All 101 original paths are reconciled, all six shared obligations have reviewers, and every current first-party Rust behavior has a mapped Rattle implementation. The historical exporter’s external dependency and preserved original evidence are clearly identified.
- [ ] Every source row has owner evidence and independent review. No row remains queued, blocked or in rework. No placeholder, hidden Rust fallback, unresolved internal call, guessed critical interface or silently omitted mode remains.
- [ ] All six rooms, the calibration lobby, supported player commands, content, graphics, controls, audio, saves, settings, authoring, Studio, diagnostics and evidence behavior have been traced through callers and consumers.
- [ ] All cross-module questions have written answers. All changes since the last review have been reread. The baseline and user data remain unchanged.
- [ ] A final handoff lists the pinned revisions, source roots, mode and interface map, format compatibility, deliberate differences, native assumptions and open machine-only uncertainties.

If a real dependency prevents completion after all independent work is exhausted, use **Incomplete — blocked** with the affected rows and exact missing information. Never convert missing code into a machine-only uncertainty.

Always include this statement in the handoff.

> This is a source-only rewrite. No compiler, proof checker, test, engine, renderer, audio device or editor was run. Syntax and type acceptance, proof obligations, native ABI behavior, visual and audio fidelity, actual save interoperability and performance remain unverified.

## 8. Source references for agents

The pinned implementation takes priority over a stale comment or earlier design proposal. Keep documented differences visible.

| Topic | Primary reading |
| --- | --- |
| Workspace and scope | [Workspace](https://github.com/AH64-dll/aero-dream-engine/blob/8ff8c509a33cb8372ec6cd6275ce99fdd6aec60d/Cargo.toml) · [Product behavior](https://github.com/AH64-dll/aero-dream-engine/blob/8ff8c509a33cb8372ec6cd6275ce99fdd6aec60d/README.md) · [Recent changes](https://github.com/AH64-dll/aero-dream-engine/blob/8ff8c509a33cb8372ec6cd6275ce99fdd6aec60d/docs/status/STATUS.md) |
| Game authority | [Lobby runtime](https://github.com/AH64-dll/aero-dream-engine/blob/8ff8c509a33cb8372ec6cd6275ce99fdd6aec60d/kernel/src/state.rs) · [Campaign step and restore](https://github.com/AH64-dll/aero-dream-engine/blob/8ff8c509a33cb8372ec6cd6275ce99fdd6aec60d/simulation/src/adventure.rs) · [Session](https://github.com/AH64-dll/aero-dream-engine/blob/8ff8c509a33cb8372ec6cd6275ce99fdd6aec60d/app/src/adventure.rs) |
| Storage and content | [Publication](https://github.com/AH64-dll/aero-dream-engine/blob/8ff8c509a33cb8372ec6cd6275ce99fdd6aec60d/app/src/persistence.rs) · [Slots](https://github.com/AH64-dll/aero-dream-engine/blob/8ff8c509a33cb8372ec6cd6275ce99fdd6aec60d/app/src/slots.rs) · [Content](https://github.com/AH64-dll/aero-dream-engine/tree/8ff8c509a33cb8372ec6cd6275ce99fdd6aec60d/content/src) |
| Graphics and tools | [Presentation](https://github.com/AH64-dll/aero-dream-engine/tree/8ff8c509a33cb8372ec6cd6275ce99fdd6aec60d/presentation/src) · [Studio](https://github.com/AH64-dll/aero-dream-engine/blob/8ff8c509a33cb8372ec6cd6275ce99fdd6aec60d/tools/STUDIO.md) · [Developer protocols](https://github.com/AH64-dll/aero-dream-engine/blob/8ff8c509a33cb8372ec6cd6275ce99fdd6aec60d/dev/PROTOCOL.md) |
| Rattle | [Project status](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/README.md) · [Language reference](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/docs/REFERENCE.md) · [Guide](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/docs/GUIDE.md) |
| Native boundaries | [Foreign calls](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/compiler/backend/abi/ffi/README.md) · [File APIs](https://github.com/anthropics/rattle/tree/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/library/std/src/fs) · [Assumptions and limits](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/docs/THREAT_MODEL.md) |
