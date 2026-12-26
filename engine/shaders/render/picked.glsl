// Passes that trace rays only for some pixels list them first, so that every lane has one: a group of lanes is as slow as
// its slowest.
layout(buffer_reference, scalar) buffer Picked {
    uvec3 groups;   // for the indirect dispatch
    uint count;
    uint at[];      // x, and y above it
};

// The one of its 2 by 2 pixels that has the ray in this frame.
ivec2 picked_of(Frame f, ivec2 pixel) {
    ivec2 quad = pixel >> 1;
    uint h = uint(quad.x) * 0x8da6b343u ^ uint(quad.y) * 0xd8163841u;
    uint n = ((h ^ (h >> 15)) * 0x2c1b3c6du >> 13) + f.number;
    // Across first, then the other two.
    const ivec2 steps[4] = ivec2[4](ivec2(0, 0), ivec2(1, 1), ivec2(1, 0), ivec2(0, 1));
    return min(quad * 2 + steps[n & 3u], ivec2(f.size) - 1);
}

void pick_none(Picked list) {
    list.groups = uvec3(0, 1, 1);
    list.count = 0u;
}
void pick(Picked list, ivec2 pixel) {
    uint number = atomicAdd(list.count, 1u);
    if ((number & 63u) == 0u) atomicAdd(list.groups.x, 1u);
    list.at[number] = uint(pixel.x) | uint(pixel.y) << 16;
}
