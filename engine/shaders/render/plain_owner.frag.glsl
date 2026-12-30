#version 460
layout(location = 0) flat in uint owner;
layout(location = 0) out uvec2 seen;
void main() { seen = uvec2(owner, 0); }
