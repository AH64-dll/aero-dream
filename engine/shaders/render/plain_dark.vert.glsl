#version 460
// What throws a shadow, as the sun sees it. The processor has turned it already.
#include "render/frame.glsl"
layout(buffer_reference, scalar) readonly buffer Darks { vec3 at[]; };
layout(push_constant, scalar) uniform Push { Darks corners; } push;
void main() { gl_Position = vec4(push.corners.at[gl_VertexIndex], 1); }
