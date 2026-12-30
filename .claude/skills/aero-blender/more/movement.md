# Movement from Blender

**Two kinds, both work on the lowest graphics level:**
- **Jointed toys and machines:** separate objects with parents. Each turns around its origin, by keyframes. Cheap, and right for hard things.
- **Bones:** one mesh, an armature, weights. For bodies and cloth that bend.

**Clips**
- One action is one clip, with the same name: `idle`, `run`, `slam_l`. Several actions on one armature all come along (set `use_fake_user`, or Blender forgets those that nothing uses).
- The length is from the first to the last key **on the armature itself**. If only an IK target moves, key something on the armature at both ends as well.
- IK, copy and look-at constraints are written into the clip frame by frame. The target needn't exist in the game.
- `locomotion` finds `idle walk run strafe turn jump fall land` by their names. Loops begin and end in the same pose.

**Acting:** build-up, blow, follow-through. The build-up tells the player what comes. Weight goes into the hips first, then chest, head, arms, hands. Nothing starts or stops all at once. Film it in Blender from the player's camera, 640 wide is enough, and watch it as a strip.

**Faces:** shape keys (`smile`, `blink`, `open`), animated like anything else. Apply all other modifiers before you add keys. The clip of a face is its own action, so give a mesh with a face few of them.

**In Aero**
```
set boss.animator.clip slam_l; step 20t; shot 640x640
```
`animator` blends from clip to clip (`blend` in seconds) and lays one over another (`layer_clip`, `layer_mask`). `agile` and `reach` bend a pose to what is there. `help animator` has the rest.

Watch every clip in the game once, from the player's camera, with the thing it touches in place. Numbers don't show a foot that slides.
