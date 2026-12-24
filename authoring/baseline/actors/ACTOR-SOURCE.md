Aero Dream actor rendering B17 (internal workspace checkpoint; fidelity review NOT passed).
The only source inputs consumed to generate actor assets are original editable geometry/animation,
Aero Dream B16 and the CC0 licensed Mint glTF meshes:
https://mint.gg/free-3d-models/shiba-inu-dog
https://mint.gg/free-3d-models/sleeping-curled-cat
https://mint.gg/free-3d-models/american-shorthair-cat
Exact GLBs and their authoritative source digests are in Aero-Dream-Hero-Motion-Freeze.zip.
No media frames, source screen fragments, video, depth or color plates are mapped onto any geometry.
Requires surface_maps (v3 studio), packed uv16, live soft hinge skin and Rust compatibility renderer.
Apply in existing B16-or-newer scene source: python3 patch.py apply IN_SCENES OUT_SCENES actors.json.
Only 01,03,04 are written. Existing architecture is not replaced. An exact attribute-only indexing pass
welds redundant vertices if the scene nears its display budget, without changing triangles or interpolation.
Current ARAP limb retargeting and tube fins are approximations, NOT identical to source.

B19 supersedes B17. Changes since checkpoint 1: source-space as-rigid-as-possible body/feet retarget, lower jaw with weighted buccal lining and tongue, true articulated eyelids, contact-aligned nail geometry, 3D flared dish, and a separate reusable rush-weave albedo/normal/roughness UV plus real sewn border. Cat hind feet stay still, two-bone articulated wrists reach actual different vending controls. Filtered scan diffuse coat plus high-roughness dielectric after old procedural overlay was disabled. Dolphins' continuous bankable bodies now remain inside their water volume throughout all 151 ticks. Current four sampled frames per shot are true 1080-square captures at local frames 3,17,31,53. External daylight/water-volume geometry and vegetation fixes are separate. Preserve B19 scene fields by applying only this delta; no author-source reference footage/proxies licensed for redistribution or included in this bundle. The original video remains visual reference only. This is not an approved visual match.
