# Public boundary index
These are owner-to-consumer source contracts. Native ABI details, domain codecs and all helper names live in the linked crate and seat notes, not in a generated reference.

|Boundary|Producer → consumer|Admission, unit and ownership|
|---|---|---|
|composition::Boot::open(with_support) / startup(render) / startup_manifest; identity::RunIdentity|Executable entry → both game paths, developer tools|Boot holds admitted immutable assets; player can skip opening diagnostic assets. Runtime and FrameTag have separate build/content/authority/presentation/session values, not an all-purpose release ID. Errors from missing assets/digests propagate.|
|wire::parse(bytes, cap) / encode(value,cap); digest::sha256, hash_reader; resources::Root::{view,read}|B → data, all typed services and startup|UTF-8, bounded bytes, typed projection only after lexing. Preserve members and number text until consumer applies duplicate/unknown/normalization rules. Standard OpenSSL SHA-256; byte inputs are not implicitly UTF-8 normalized. Borrow via view or get an owned copy via read.|
|content::Manifest; rules_identity; simulation::World::from_manifest|B and A → lobby authority|Cook verified cache + matching digest **or** source **or** bundled manifest. Layout, attacks and explicit validated defaults fed to World. No resource I/O in simulation tick.|
|kernel::state::Runtime::{schedule,tick,checkpoint,restore}; simulation::World::step|A → lobby shell / scene|Edges ordered (tick,source,seq), at most 4,096 pending; focus and held state kept per source. tick stages a candidate, returns immutable events/view/hash once accepted; restore validates typed envelope before replacing state.|
|kernel::clock::StepClock::advance(u128); session::pending::PendingInput::{poll,take}; simulation::adventure::Adventure::step|F's device/input + A's clock → D|Nanoseconds/60 Hz, eight-step cap. Edge survives a zero-step poll; a later ordinary step consumes it once. Integer mm/axes, zero-based event ordinals, captured combat/transition timers; no graphics callbacks into authoritative steps.|
|Adventure::{view,objects,checkpoint,restore}; session_core::SessionContext|D → F session, E Studio and A slots|Current schema 3, 8,192-byte raw maximum; owned world/cross-field invariants, immutable shared campaign assets. SessionContext carries distinct build, authority, session, shader and layout fields. Key v2 exception and field maps in D-FIELDS.md.|
|scene::lobby::view; session::scene::scene_options; renderer::OfflineRenderer::{new,desktop,render,preview_overlay,draw_desktop}; platform::Window::show|A/D/F immutable inputs → C renderer → F device|mm to metres and full vs half-extents exactly at scene construction. Direct desktop draws are different from RGBA8 captures. CPU copy must require the full requested tag before presenting. Preview cannot establish active stamps. Whether a person saw a frame is unknown.|
|sound::LiveMix / platform::Playback::queue|F events and audio settings → SDL|48,000 Hz signed 16-bit mono, 800 samples per tick; caps and unavailable-device states detailed in F.md. Stereo pan math helpers are preserved without substituting stereo playback.|
|storage::{preflight_distinct,read_capped,write_save_new}; progress::Slot::{open,publish}; Studio Project::save|A → F strict save, import, progress slot, E project|No overwrite for new objects. slot id is 20-digit decimal; progress cap 32,768, strict compatibility and explicit recovery. Settings intentionally use a different locked replacement path.|
|dev::live::Bound::request<G:GameIo>; aero-lab request dispatch / Project::save|Dedicated tool host → controlled player/author IO, Python shell|Local host sets role, no generic command runner. Accepted request replay precedes fresh admission; a preview or stale base cannot edit an active generation. Read E.md and source for distinct fixture/CLI/MCP/Lab schemas.|
|verification::score(&Run, Claim) -> Score|Independent submitted evidence + expected stamp → offline evaluator|Returns pass/fail/unassessed; privileged, synthetic, replay, offscreen and physical observations are not interchangeable. No feedback into game.|
|Developer diagnostics and historical exporter|Frozen inputs and static tool roots → explicit artifacts selected by operator|Fixed gate/worker and media adapters isolated from release player. No guessed cda9dd5 authority; its archived input evidence isn't replaced by new results.|

## Publication decision table
|Point of failure|Public destination|Caller disposition|
|---|---|---|
|Unacceptable path, alias, existing destination, stale head, unavailable input|Untouched|Refuse before publication.|
|Exclusive scratch allocation, write, pre-link sync or bounded same-handle readback|Untouched|Refuse and clean only the scratch. Changed bytes, truncation and trailing bytes all fail.|
|Another writer wins the final hard link|Competitor remains|Do not replace it, report failure, do not advance in-memory project revision or slot generation.|
|Hard link succeeds; scratch cleanup fails|Our destination already published|Report cleanup warning; do not retry a second generation for that operation.|
|Hard link succeeds; directory sync fails|Our destination already published|Report durability warning, not failed publication. No promise beyond the actual filesystem.|
|Preferences arrive late or are cancelled|Original preferences remain|Revalidate locked preimage before a deliberate replacement; never use immutable-slot recovery semantics for preferences.|

