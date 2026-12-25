#version 460
#include "aero.glsl"
layout(push_constant, scalar) uniform Push { vec4 color; float size; } push;
layout(location = 0) out vec4 color;
void main() { color = push.color; }
