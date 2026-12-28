#version 460
layout(location = 0) flat in uvec2 owner;
layout(location = 0) out uvec2 result;
void main() { result = owner; }
