#version 460
// Whose each pixel is, for agents that play and editors that are clicked in.
#include "render/plain.glsl"
layout(location = 0) flat out uint owner;
void main() {
    gl_Position = push.corners.at[gl_VertexIndex].clip;
    owner = push.corners.at[gl_VertexIndex].owner;
}
