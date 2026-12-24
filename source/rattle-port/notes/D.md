# D: deterministic simulation

Source references: engine 8ff8c509a33cb8372ec6cd6275ce99fdd6aec60d; Rattle 3237c1496bb7566637d2bacf51c67d8c984d4e56. Source inspection only. Rules and room data belong to a caller-supplied immutable catalog outside state bytes; do not reload this per frame or serialize it.

## Order recorded before decomposing Adventure::step
1. Reject invalid axes/tick before clearing unfocused input, or advancing time. Then advance one tick and start empty event list (ordinal = index). Pending fade consumes whole tick even if entering Dream Lab. Due flip emits gravity and consumes interact. Seated consumes tick, optionally stands. Dead consumes tick; explicit retry arms timer, due timer restores combat and emits enter then retry.
2. Expire regather, open, arcade timeout in order. Open-expiry resets slam clock/mask before contact. Turn first; face 0=-Z, 1=+X, 2=+Z, 3=-X. Derive support at old X/Z. Swim ascends/dives; otherwise jump, gravity, glide then vertical clamp. Move X then Z; slide precedes dash with shared cooldown. Emit changed water and submerge state. Remake due desk only when outside its padded footprint.
3. Swap cancels swing. Aim/tune requires Scientist, tuner, area 3, live boss and no OPEN; fifth distinct aimed toy emits unmade then open. Interrupt cancels; Ren attack latches three clocks at start. Contact at age in [begin,end), then one miss only on last eligible age; consume recovery after contact. Guard consumes swing. If damage crosses 20 or 10, emit hit then verse, close and reset; zero emits hit then defeated. Warn then impact; death clears stale swing/gather/mask and returns without interact.
4. Interact last. Nearest uses inclusive squared distance, strict forward projection when aiming, inclusive 350mm lateral band, distance then lexicographic ID tie. No named-object activation in ordinary input. Render reads do not advance time.

|Room|Transition|Boundary/failure|
|---|---|---|
|Deep End|Three unique valve IDs; valve then unlock. Interact at selected drain, instant enter or fade then enter.|Pool inclusive x=2600..3800, z=-5500..-1100; submerge when y+1550 < -220. Wrong portal unavailable; already collected valve does not re-emit.|
|Dream Lab|Desk scatter captures seed/duration; wait outside footprint for solid. Flip sets ever_flipped; both required to enter Neighborhood.|Effect counter/seed wrap at 32 bits. Same-tick due flip clears interact before new actions.|
|Neighborhood|Six distinct memories; sixth emits memory then audio. Tuner equip requires all six; exit requires tuner.|Seat consumes full tick until interact to stand; regular movement cannot unseat.|
|Lullaby|Five aimed toys open heart per verse; Ren alone can swing. Boss at zero unlocks exit; retry emits enter then retry.|At close tick a previously in-range attack guards, not hits. Newly tuned opening is resolved first, but swapping cancels pending swing; don't invent simultaneous actors.|
|Arcade|Strict green → blue → apricot. First arms 240 ticks; third cancels. Portal only at progress 3; first stamps then enters Broken Sky.|Timeout precedes same-tick beacon attempt; wrong beacon unavailable.|
|Broken Sky|Overlook beacon emits lookout/horizon carrying stamp.|No further room transition or reward.|

## Distinct authority paths
* Lobby: kernel state owns queued input; World::step owns movement, latch/chain/freeze/contacts. Lobby schema 2 profile lobby-authority-v2, 16,384 bytes. Not the campaign schema-2 importer.
* Campaign: F consumes ordinary input → Adventure::step; views/cues/objects read immutable state. Schema 3 standalone checkpoints, 8,192 bytes. Open, regather, slam, action, retry, fade and desk clocks are independent.
* K3 batch and Gate are evaluator-only; no game call may substitute these for Lullaby's contact. Old exporter cannot recreate absent historical state.

## Mid-swing paper trace (D/F, D/A)
Checkpoint stores tick, action_start, action_landed, swing_clock, rev/rules, actor/area, position/facing, boss, mask, open_until, last_slam and slam_clock. After restore next ordinary input advances one tick; no event ordinal is carried from prior tick. A live rules edit changes the next attack and next slam, not captured intervals. On a close-at-contact tick closed is first of these events, align+eligible emits guard, and action_landed suppresses miss. An unopened/unaligned swing emits miss only at end-1; interrupted swings emit neither. The final per-row source receipts are in D-rows.md; D-FIELDS.md maps persisted keys. Destination execution and actual parity were not performed.
