// Water in the air. Each drop of the physics is drawn as a few smaller ones that spread while they fall. Matches
// crates/aero-render/src/water.rs.
#include "render/frame.glsl"
struct Flying { vec3 at; vec3 speed; float volume; float age; };
layout(buffer_reference, scalar) readonly buffer Flyings { Flying at[]; };
layout(push_constant, scalar) uniform Push { Frame frame; Flyings drops; float late; } push;
// So many are drawn for one. The last is the mist around it.
const uint PARTS = 6;
// Pixels of the picture for each of these, along one side. water.comp has it too.
const float COARSE = 2.0;
