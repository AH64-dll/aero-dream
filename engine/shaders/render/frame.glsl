// What every pass of the renderer shares. Matches crates/aero-render/src/data.rs.
#include "aero.glsl"

struct Vertex { vec3 position; uint normal; vec2 uv; };

// Up to 64 vertices and 124 triangles that are culled and drawn together.
struct Cluster {
    vec4 sphere;
    vec4 cone;          // its axis, and the sine beyond which every triangle faces away
    uint first_vertex;  // in `corners`
    uint first_triangle;
    uint vertices;
    uint triangles;
    // It is drawn while its own mistake is too small to be seen, but that of the coarser one above it isn't.
    vec4 own;
    vec4 above;
    float own_error;
    float above_error;
};

layout(buffer_reference, scalar) readonly buffer Vertices { Vertex at[]; };
layout(buffer_reference, scalar) readonly buffer Clusters { Cluster at[]; };
layout(buffer_reference, scalar) readonly buffer Words { uint at[]; };
layout(buffer_reference, scalar) buffer Counters { uint at[]; };

layout(buffer_reference, scalar) buffer Spheres { vec4 at[]; };

// What 64 clusters in a row have in common, so that most of them need no look.
struct Block {
    vec4 sphere;        // around all that they draw
    vec4 wide;          // around all of their `own` and `above`
    float least_own;
    float most_above;
};
layout(buffer_reference, scalar) readonly buffer Blocks { Block at[]; };

struct Mesh {
    Vertices vertices;
    Clusters clusters;
    Words corners;      // numbers of vertices, for each cluster
    Words triangles;    // three corners of the cluster, 8 bits each
    Words rays;         // three vertices for each triangle that rays hit
    Vertices before;    // where its vertices were in the last frame
    Words colors;       // of the vertices, 8 bits each, or 0. For ground two words: how much of each look
    Spheres spheres;    // around the clusters of a mesh that bends, or 0
    vec4 whole;         // around all of a mesh that bends
    float ray_error;    // metres between the triangles for rays and the finest ones, at scale 1
    float unit;         // metres for a unit of the clusters' errors, at scale 1
    uint top;           // the one cluster that stands for all others when they are far, or 0xffffffff
    uint is_sided;      // 1: each side shows a picture once
    Words cut;          // for pieces of leaves: the number of the triangle, and where in it they are
    Blocks blocks;      // one for every 64 clusters, or 0
    Vertices rest;      // the vertices of a mesh that bends as they are at rest, or 0
    Vertices hits;      // those that rays hit of a mesh that bends, which may be a moment late, or 0
};
// Where rays find the corners of what they hit.
Vertices hit_vertices(Mesh m) { return uint64_t(m.hits) != 0ul ? m.hits : m.vertices; }

struct Instance {
    vec4 rows[3];       // the first three rows of its matrix
    vec4 before[3];     // and those of the last frame
    uint mesh;
    uint material;
    uint entity;
    float size;         // the largest scale
    uint flags;         // 1: it never moves by itself
    float sway;         // how far wind moves its leaves. Below 0 for those with the picture of eight kinds
};

struct Material {
    vec4 color;
    vec3 shine;         // light that it sends out, whatever its colour
    float glow;         // and light in its own colour
    float roughness;
    float metal;
    float clear;
    float cutoff;       // less opaque parts are holes
    vec2 repeat;
    // Images, by their numbers. 0 is none.
    uint image;
    uint bumps;         // red and green lean the normal
    uint surface;       // red is how open it is, green is roughness, blue is metal
    uint shine_image;
    uint flags;
    uint first_look;    // of ground: the first of its eight materials
    float coat;         // a clear layer on top
    float coat_rough;
    float fuzz;         // soft fibres
    float waxy;         // light goes in and comes out elsewhere
    float sway;         // see Instance
};
const uint GRID = 1, HOLES = 2, THIN = 4, GROUND = 8, METRIC = 16, RAW = 32;

struct Light {
    vec3 position;
    float reach;
    vec3 color;         // times its power
    float size;
    vec3 forward;
    float cone;         // cosine of half its angle, or -1 if it shines all around
};

// Some clusters of one instance: what one group of the cull shader looks at.
struct Chunk { uint instance; uint first; uint count; };

struct View {
    mat4 matrix;
    mat4 before;        // of the last frame
    vec4 planes[5];     // point inwards: left, right, bottom, top, near
    vec3 eye;
    uint hides;         // 1 if things behind others are skipped
    float detail;       // pixels for a metre, at a distance of one metre if it isn't flat
    uint is_flat;
};

layout(buffer_reference, scalar) readonly buffer Meshes { Mesh at[]; };
layout(buffer_reference, scalar) readonly buffer Instances { Instance at[]; };
layout(buffer_reference, scalar) readonly buffer Materials { Material at[]; };
layout(buffer_reference, scalar) readonly buffer Lights { Light at[]; };
layout(buffer_reference, scalar) readonly buffer Chunks { Chunk at[]; };
layout(buffer_reference, scalar) readonly buffer Views { View at[]; };

// Which lamps reach where. Matches cells.rs.
layout(buffer_reference, scalar) readonly buffer Cells {
    ivec3 corners[4];
    float sizes[4];
    Words starts;
    Words list;
};

// Light that arrives at a point in the air from all sides. Matches probes.rs.
struct Probe {
    uint light[6];      // for each colour, four 16-bit numbers: the mean, and how it leans
    uint key;           // where it is in the world, to notice when its place is given to another
    uint place;         // 8 bits each: how far it is moved from its corner of the grid, and how often it was refreshed. 255: useless
};
layout(buffer_reference, scalar) buffer Probes { Probe at[]; };

// What light arrives at a surface that rays meet, see known.glsl.
struct Known {
    uint key;           // of its place in the world, or 0
    uint light[2];      // four 16-bit numbers: a colour, and how much of the sun gets here
    uint when;          // the last frame in which it was asked for anew, and in the low 8 bits how often
};
layout(buffer_reference, scalar) buffer Knowns { Known at[]; };

// How bright the picture is, for exposure.
layout(buffer_reference, scalar) buffer Meter { float light; float pad[3]; };

layout(buffer_reference, scalar) readonly buffer Frame {
    mat4 matrix;        // world to the screen, moved by less than a pixel each frame
    mat4 inverse_matrix;
    mat4 steady;        // without that movement
    mat4 steady_before;
    vec3 eye;
    float near;
    vec3 sun;           // towards it
    float sun_size;
    vec3 sun_color;
    float sky_light;
    vec3 fog_color;
    float fog;          // part that is lost per metre
    vec2 size;
    vec2 output_size;
    vec2 jitter;        // in pixels
    vec2 jitter_before;
    float time;
    float exposure;
    float clouds;
    uint number;        // of the frame
    uint light_count;
    uint chunk_count;
    uint flags;
    uint most_clusters;
    vec4 cascades[4];   // for each: metres it covers, texel size, and how much of its quarter of the shadow image it uses
    Meshes meshes;
    Instances instances;
    Materials materials;
    Lights lights;
    Chunks chunks;
    Views views;        // 0 is the camera, then one for each cascade
    // Images, by their numbers.
    uint visible;
    uint depth;
    uint pyramid;
    uint pyramid_mips;
    uint color;         // rgb is the root of the surface, a is metal
    uint normal;        // xyz, and roughness
    uint motion;        // xy, and in z how far rays start above the surface
    uint light;
    uint history;
    uint sky;
    uint shadows;
    uint bloom;
    uint dark;          // how much of the sky each pixel sees
    uint glow;          // and how open it is
    uint resolved;
    uint cover;         // how much of each pixel of the output is solid, and not sky
    // Look
    float bloom_part;
    float contrast;
    float saturation;
    float warmth;
    float vignette;
    float grain;
    float fade;
    float flat_height;
    Meter meter;
    uint64_t rays;      // 0 if nothing can be traced
    Cells cells;
    Probes probes;
    Counters spans;     // 64 for each probe: how far things are around it, and the square of that
    Counters wanted;    // for each probe the last frame in which somebody asked for it
    Knowns known;
    uint64_t asks;      // see known.glsl
    uint most_asks;
    uint dice;          // random numbers for land, see ground.glsl
    uint lamps;
    uint lamps_whole;
    uint mirror;
    uint fog_air;       // the volume of fog, summed up, or 0
    uint gathered;      // light from everywhere at every second pixel, or 0
    uint gathered_lean;
    uint sun_seen;      // 0 if shadows come from the shadow image
    uint cloud_shade;   // a map of the light that clouds let through, or 0
    vec2 size_before;   // of the last frame, which may have had more or fewer pixels
    uint64_t airs;      // boxes of smoke, see air.glsl
    uint air_count;
    float fog_thins;    // how much thinner fog gets with each metre of height
    uint64_t feedback;      // 1 uint per 8x8 tile: (tex_id << 8) | clamp(rel_lod + 16, 0, 31)
    uint64_t min_lods;      // float min_lod per texture id (smooth fade-in)
    uint64_t current_mips;  // uint top loaded mip index per texture id
    uint feedback_cols;
    uint feedback_rows;
    uint tex_table_len;
    uint own;               // the entity whose eyes these are, plus one: its head isn't drawn
    vec3 sun_above;         // the sun's light before air takes some of it
    uint water_count;
    vec3 day_sun;           // towards the sun, also when `sun` is the moon
    float night;            // 0 by day, 1 when the sun is far down
    uint64_t waters;        // see water.glsl
    uint64_t weather;       // see weather.glsl, or 0 when it is dry
    vec3 wind;
    float leaf_time;        // of this picture, and of the last one
    float leaf_time_before;
    vec4 neck;              // where the neck of `own` is drawn, and how high it is at rest
    uint part;              // what is shown instead of the whole picture, or 0. See PART_BRIGHT
    float land_ends;        // how far the ground goes, or 0 if there is none that ends
    ivec2 asked;            // the pixel that somebody wants to know all about,
    uint64_t told;          // and where that is written to, or 0
    vec4 high;              // clouds of ice: how much, how torn, and the way that their threads run
    vec2 high_drift;        // how far the wind has moved them, and which ones they are
    uint64_t sheets;        // the game's surfaces, or 0
};

// One of the game's surfaces. Matches surfaces_card.rs. The image is multiplied onto the root of the colour, 128 is once.
struct Sheet { uint image; uint lean; float over; float shine; };
layout(buffer_reference, scalar) readonly buffer Sheets { Sheet at[32]; };
vec4 on_sheet(uint image, vec2 uv, vec2 uv_x, vec2 uv_y) {
    return textureGrad(sampler2D(textures[nonuniformEXT(image)], samplers[SMOOTH_REPEAT]), uv, uv_x, uv_y);
}

// All about one pixel. Matches told.rs.
layout(buffer_reference, scalar) writeonly buffer Told { vec4 at[]; };
bool is_asked(Frame f, ivec2 pixel) { return f.told != 0ul && pixel == f.asked; }

// Parts of a picture, in the order of aero_game::PARTS. The first is the whole picture in other colours, and the light
// pass draws the others alone. Up to PART_THROUGH they are numbers from 0 to 1, and light after that.
const uint PART_BRIGHT = 1, PART_COLOR = 2, PART_NORMAL = 3, PART_ROUGH = 4, PART_METAL = 5, PART_FAR = 6, PART_OPEN = 7, PART_SHADOW = 8,
    PART_THROUGH = 9, PART_LIGHT = 10, PART_SUN = 11, PART_LAMPS = 12, PART_AROUND = 13, PART_MIRROR = 14, PART_GLOW = 15;
bool is_alone(Frame f) { return f.part > PART_BRIGHT; }

layout(buffer_reference, scalar) buffer StreamFeedback { uint at[]; };
layout(buffer_reference, scalar) readonly buffer LodClamps { float at[]; };
layout(buffer_reference, scalar) readonly buffer CurrentMips { uint at[]; };

float tex_current_mip(Frame f, uint tex) {
    float mip = 0.0;
    if (f.current_mips != 0ul && tex < f.tex_table_len) {
        mip = float(CurrentMips(f.current_mips).at[tex]);
    }
    return mip;
}

float tex_min_lod(Frame f, uint tex) {
    float clamp_lod = 0.0;
    if (f.min_lods != 0ul && tex < f.tex_table_len) {
        clamp_lod = LodClamps(f.min_lods).at[tex];
    }
    return clamp_lod;
}

// Samples with 8x anisotropic filtering via textureGrad, lengthening gradients when min_lod clamps fade-in.
// Returns signed relative mip biased by +16 (0..=31 encodes -16..=+15) in `rel_code`.
vec4 sample_streamed(Frame f, uint tex, vec2 uv, vec2 ux, vec2 uy, out uint rel_code) {
    vec2 sz = vec2(textureSize(textures[nonuniformEXT(tex)], 0));
    vec2 dx = ux * sz, dy = uy * sz;
    float d0 = length(dx), d1 = length(dy);
    float rho = max(min(d0, d1), max(d0, d1) * 0.125);
    float rel_lod = log2(max(rho, 1e-6));
    rel_code = uint(clamp(int(floor(rel_lod)) + 16, 0, 31));
    float clamp_lod = tex_min_lod(f, tex);
    if (clamp_lod > 0.0) {
        float target = exp2(clamp_lod);
        if (rho < target) {
            float k = target / max(rho, 1e-6);
            ux *= k;
            uy *= k;
        }
    }
    return textureGrad(sampler2D(textures[nonuniformEXT(tex)], samplers[SMOOTH_REPEAT]), uv, ux, uy);
}

void write_feedback(Frame f, ivec2 pixel, uint fb_entry) {
    if (f.feedback == 0ul || fb_entry == 0u) return;
    uint rx = f.number & 7u;
    uint ry = (f.number >> 3u) & 7u;
    if (uint(pixel.x & 7) == rx && uint(pixel.y & 7) == ry) {
        uint col = uint(pixel.x >> 3);
        uint row = uint(pixel.y >> 3);
        if (col < f.feedback_cols && row < f.feedback_rows) {
            StreamFeedback(f.feedback).at[row * f.feedback_cols + col] = fb_entry;
        }
    }
}

// FRESH: what earlier frames showed was something else, though all that they found out about light is still true.
const uint FIRST_FRAME = 1, RICH = 2, GLASS = 4, SPARE = 8, FRESH = 16;
// Smoother surfaces than the first mirror with rays of their own, rougher ones than the last guess from gathered light.
const float MIRROR_START = 0.32, MIRROR_END = 0.42;

vec3 place(vec4 rows[3], vec3 p) {
    vec4 v = vec4(p, 1);
    return vec3(dot(rows[0], v), dot(rows[1], v), dot(rows[2], v));
}

float high_noise(vec2 p) {
    vec2 low = floor(p), t = p - low;
    t = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    uvec2 q = uvec2(ivec2(low));
    vec4 h;
    for (int i = 0; i < 4; i++) {
        uvec2 c = q + uvec2(i & 1, i >> 1);
        uint n = c.x * 0x27d4eb2du ^ c.y * 0x165667b1u;
        n = (n ^ (n >> 15)) * 0x85ebca6bu;
        h[i] = float((n ^ (n >> 13)) & 0xffffu) / 65535.0;
    }
    return mix(mix(h.x, h.y, t.x), mix(h.z, h.w, t.x), t.y);
}
// What `model.profile` says about a surface. The others only change how it looks close by.
const uint GRASS_BLADES = 1, MEADOW = 2, PLANT = 8, FALLING = 9, LIGHT_NET = 10;

// How much of a gust is over a place, from 0 to 1. Gusts are some metres wide and run over land with the wind. All plants bend
// to the same ones, and far meadows shine where they pass.
float gust_at(vec2 at, vec2 way, float speed, float time) {
    float along = dot(at, way), over = dot(at, vec2(-way.y, way.x));
    return smoothstep(0.32, 0.72, high_noise(vec2(along * 0.16 - time * (0.25 + 0.4 * speed), over * 0.10) + 40.0));
}
// Wind bends weak plants much sooner than it breaks strong ones.
float wind_force(float speed) { return speed / (1.2 + speed); }

// Where wind has moved a point of a blade, a flower or a leaf that is held at one end. uv.x is 0 where it is held and 1 at its
// free end. uv.y is its length in centimetres, and behind the point a number of its own: 14.37 is 14 cm, number 0.37.
vec3 plant_bends(Frame f, vec3 at, vec2 uv, float time) {
    float speed = min(length(f.wind.xz), 20.0), free = clamp(uv.x, 0.0, 1.2);
    if (speed < 0.001 || free <= 0.0) return vec3(0);
    vec2 way = f.wind.xz / speed, across = vec2(-way.y, way.x);
    float high = uv.y < 0.0 ? 0.14 : floor(uv.y) * 0.01, own = uv.y < 0.0 ? 0.5 : fract(uv.y);
    float along = dot(at.xz, way), over = dot(at.xz, across), force = wind_force(speed);
    // A gust leans on it, small eddies in the gust pull it to all sides, and then it swings back, again and again. Neighbours
    // swing nearly together, and a wave of that runs through the meadow.
    float gust = gust_at(at.xz, way, speed, time);
    float eddy = high_noise(vec2(along * 1.1 - time * (0.8 + 0.6 * speed), over * 0.9) + 90.0) - 0.5;
    float turn = time * 3.9 - along * 2.4 - over * 0.9 + eddy * 2.5 + own * 1.1;
    float swing = sin(turn) * (0.25 + 0.9 * gust), quiver = sin(time * (6.0 + 1.5 * own) + own * 40.0 + along * 3.0);
    vec2 lean = way * (0.05 + 0.50 * gust + 0.55 * eddy + 0.62 * swing + 0.09 * quiver)
        + across * (0.50 * eddy + 0.36 * sin(turn * 0.5 + own * 2.0) * (0.3 + 0.7 * gust) + 0.07 * quiver);
    lean *= force * free * (0.3 + 0.7 * free);
    lean /= sqrt(1.0 + 0.6 * dot(lean, lean));
    // It keeps its length, so what leans also sinks.
    return vec3(lean.x, -0.5 * dot(lean, lean), lean.y) * high;
}

// Water that falls in front of a thing, which lets one see through it: threads that get faster and longer on their way down.
// uv.x are metres to the side and uv.y metres below the edge that it falls from. x is how much of it hides what is behind,
// y how white it is.
const float FALL_START = 0.7;
float fall_speed(float down) { return sqrt(FALL_START * FALL_START + 2.0 * 9.81 * max(down, 0.0)); }
vec2 falling(vec2 uv, float time) {
    // Each drop has been on its way for this long, so what is drawn by that falls as it does.
    float since = (fall_speed(uv.y) - FALL_START) / 9.81 - time, down = max(uv.y, 0.0);
    float ropes = high_noise(vec2(uv.x * 6.0 + 0.7 * high_noise(vec2(uv.x * 2.0, since * 1.5) + 7.0), since * 0.8));
    float threads = high_noise(vec2(uv.x * 30.0, since * 3.2) + 20.0), drops = high_noise(vec2(uv.x * 62.0, since * 11.0) + 60.0);
    // Below the edge it is a skin that breaks up more and more.
    float torn = smoothstep(0.0, 1.6, down), much = mix(0.25 + 0.35 * threads, smoothstep(0.47, 0.68, 0.5 * ropes + 0.33 * threads + 0.17 * drops), torn);
    return vec2(much * smoothstep(0.0, 0.05, down), clamp(0.25 + 0.5 * torn * drops + 0.6 * smoothstep(0.55, 0.85, ropes) * threads, 0.0, 1.0));
}

// The net of light that waves throw at a wall or a ceiling, for a sheet right in front of it. For places that no water of the
// world shines at, and for pictures without rays. uv is in metres.
float light_net(vec2 uv, float time) {
    uv += 0.22 * vec2(high_noise(uv * 2.1 + vec2(time * 0.21, 3.0)), high_noise(uv * 2.1 + vec2(9.0, -time * 0.17)));
    float sum = 0.0;
    for (int i = 0; i < 2; i++) {
        vec2 p = i == 0 ? uv * 2.3 : vec2(0.8 * uv.x + 0.6 * uv.y, 0.8 * uv.y - 0.6 * uv.x) * 3.1 + 17.0;
        float away = high_noise(p + vec2(time * 0.33, 0)) - high_noise(p.yx + vec2(41.0 - time * 0.27, 23.0));
        sum += (i == 0 ? 1.0 : 0.7) / (1.0 + away * away * 1500.0) + 0.06 / (1.0 + away * away * 60.0);
    }
    return sum * (0.35 + 0.9 * high_noise(uv * 0.9 + time * 0.12));
}

// Leaves never go further than this many metres in the wind.
float sway_reach(Frame f, Instance instance) {
    float speed = min(length(f.wind.xz), 20.0);
    uint profile = (instance.flags >> 8u) & 255u;
    if (profile == GRASS_BLADES) return 0.2 * wind_force(speed);
    if (profile == PLANT) return 0.35 * wind_force(speed);
    return abs(instance.sway) * (0.03 + 0.028 * speed);
}
// Where wind has moved a corner of a picture of leaves. Those are tied to their twig at the lower edge.
// Nobody sees the own head, only its shadow and its mirror image: for the own eyes it is drawn into the neck.
vec3 without_head(Frame f, Instance instance, Mesh mesh, uint corner, vec3 at) {
    if (instance.entity + 1u != f.own || uint64_t(mesh.rest) == 0ul) return at;
    return mix(at, f.neck.xyz, smoothstep(0.0, 0.04, mesh.rest.at[corner].position.y - f.neck.w));
}

vec3 in_wind(Frame f, Instance instance, vec3 at, vec2 uv, float time) {
    uint profile = (instance.flags >> 8u) & 255u;
    if (profile == GRASS_BLADES || profile == PLANT) return at + plant_bends(f, at, uv, time);
    if (instance.sway == 0.0) return at;
    float speed = min(length(f.wind.xz), 20.0);
    if (speed < 0.05) return at;
    vec2 way = f.wind.xz / speed;
    float free = 1.0 - (instance.sway < 0.0 ? fract(uv.y * 2.0) : clamp(uv.y, 0.0, 1.0));
    float down = dot(at.xz, way), over = dot(at.xz, vec2(-way.y, way.x));
    // Gusts run over the crown, boughs swing in their own time, and leaves tremble.
    float gust = 0.55 + 0.45 * sin((down - time * (3.0 + speed)) * 0.21 + over * 0.13 + at.y * 0.10);
    float swing = sin(time * (0.9 + 0.05 * speed) + at.x * 0.61 + at.z * 0.47 + at.y * 0.33);
    float cross_swing = sin(time * (1.2 + 0.05 * speed) + at.x * 0.39 - at.z * 0.72 + at.y * 0.51 + 1.7);
    vec3 shake = sin(time * vec3(6.1, 7.3, 5.2) + at.yzx * 5.3 + at.zxy * 3.1);
    vec3 move = vec3(way.x, -0.25, way.y) * (gust * (0.45 + 0.55 * swing)) + vec3(-way.y, 0.15, way.x) * (0.45 * cross_swing);
    move += shake * 0.10 * gust;
    float reach = abs(instance.sway) * (0.02 + 0.020 * speed);
    return at + move * (reach * (0.12 + 0.88 * free));
}
vec3 turn(vec4 rows[3], vec3 d) {
    return vec3(dot(rows[0].xyz, d), dot(rows[1].xyz, d), dot(rows[2].xyz, d));
}

// As thin as paper: light that falls on one side comes out of the other.
bool is_thin(Material m) {
    uint profile = (m.flags >> 8u) & 255u;
    return (m.flags & HOLES) != 0u || profile == GRASS_BLADES || profile == PLANT;
}

// What more than colour, normal and roughness a pixel's surface has. Only asked where some material has any of it.
struct Rich { float coat; float coat_rough; float fuzz; float waxy; bool is_leaf; };
Rich rich_at(Frame f, ivec2 pixel) {
    if ((f.flags & RICH) == 0u) return Rich(0.0, 0.0, 0.0, 0.0, false);
    uint owner = texelFetch(texture_ids[f.visible], pixel, 0).x;
    if (owner == 0u) return Rich(0.0, 0.0, 0.0, 0.0, false);
    Material m = f.materials.at[f.instances.at[owner - 1u].material];
    return Rich(m.coat, m.coat_rough, m.fuzz, m.waxy, m.waxy >= 0.5 && is_thin(m));
}
// How rough the outermost layer is, which is the one that mirrors.
float outer_rough(Rich rich, float rough) { return rich.coat > 0.0 ? rich.coat_rough : rough; }

// Unit vectors as two 16-bit numbers on an unfolded octahedron.
vec3 unfold(uint packed) {
    vec2 e = unpackSnorm2x16(packed);
    vec3 v = vec3(e, 1.0 - abs(e.x) - abs(e.y));
    float t = max(-v.z, 0.0);
    v.x += v.x >= 0.0 ? -t : t;
    v.y += v.y >= 0.0 ? -t : t;
    return normalize(v);
}

// Middle grey, but nights stay darker than days.
float exposed(float seen, float more) {
    return exp2(clamp(-1.35 + clamp(seen - 3.0, -8.0, 4.0) * 0.14 - seen, -14.0, 8.0) + more);
}

float luminance(vec3 c) { return dot(c, vec3(0.2126, 0.7152, 0.0722)); }

// Light as the eye takes it now: mixing it in this shape keeps one spark from ruling its neighbours, by day and by night.
float eye_now(Frame f) { return (f.flags & FIRST_FRAME) != 0u ? 1.0 : exposed(f.meter.light, f.exposure); }
vec3 calm(vec3 c, float eye) { c *= eye; return c / (1.0 + luminance(c)); }
vec3 excite(vec3 c, float eye) { return c / max(1.0 - luminance(c), 1e-3) / eye; }

// Glass that no rays go through: every picture leaves out other pixels of it, so that what is behind it shows.
bool is_sieve(Frame f, Material m) { return m.clear > 0.5 && f.rays == 0ul; }

// Grass has no surface that neighbours could share: each blade looks another way. What is near in the room gets the same
// light there. The fourth number of the motion image says who is like that.
bool is_soft(Frame f, ivec2 pixel) { return texelFetch(textures[f.motion], pixel, 0).w > 0.5; }
float soft_joined(vec3 apart, float facing, float wide) {
    return exp(-dot(apart, apart) / ((0.35 + wide * 0.02) * (0.35 + wide * 0.02))) * (0.5 + 0.5 * max(facing, 0.0));
}

// Different in each pixel and frame, and spread evenly among neighbours.
float dither(uvec2 pixel, uint frame) {
    vec2 p = vec2(pixel) + 5.588238 * float(frame % 64u);
    return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
}

// Some points on a disc, evenly spread. `turned` is 0 to 1.
vec2 disc(uint i, uint count, float turned) {
    float r = sqrt((float(i) + 0.5) / float(count));
    float a = float(i) * 2.39996323 + turned * 2.0 * PI;
    return r * vec2(cos(a), sin(a));
}

// The sky map has more pixels near the horizon.
vec2 sky_uv(vec3 d) {
    float up = clamp(d.y, -1.0, 1.0);
    return vec2(atan(d.x, -d.z) / (2.0 * PI) + 0.5, 0.5 - 0.5 * sign(up) * sqrt(abs(up)));
}
// The map goes on at its sides, but not over its top: what is straight up must not mix with what is straight down.
vec2 sky_inside(vec2 uv, float high) { return vec2(uv.x, clamp(uv.y, 0.5 / high, 1.0 - 0.5 / high)); }
// Clouds of ice, thinner than anything that casts a shadow: how much of the sky they hide, and how bright they are. They are
// drawn anew wherever somebody looks, so they stay sharp where the map of the sky has too few pixels.
vec2 high_look(Frame f, vec3 way, int octaves) {
    // A flat layer that bends down behind the horizon.
    vec2 p = way.xz / (way.y + 0.07) + f.high_drift;
    float torn = f.high.y;
    p = vec2(f.high.z * p.x + f.high.w * p.y, f.high.z * p.y - f.high.w * p.x);
    // Winds at several heights pull the threads aside.
    float wide = high_noise(p * vec2(0.55, 0.4) + 3.1), bend = high_noise(p * vec2(0.9, 0.7) + 11.7);
    vec2 q = p + vec2(1.1, 0.6) * (vec2(wide, bend) - 0.5);
    vec2 thin = mix(vec2(12.0, 0.9), vec2(2.8, 6.5), torn), at = q * thin;
    float sum = 0.0, part = 0.5;
    for (int i = 0; i < octaves; i++) {
        sum += high_noise(at) * part;
        // Each octave is turned a little, more where they are torn.
        at = mat2(1.94, 0.16 + 0.8 * torn, -0.16 - 0.8 * torn, 1.94) * at + 5.3;
        part *= 0.53;
    }
    // What the finer ones would have added on average.
    sum += 0.5 * (part - 0.5 * pow(0.53, 6.0)) / 0.47;
    float many = f.high.x, there = sum * 0.72 + wide * 0.32;
    float hides = smoothstep(0.86 - 0.52 * many, 1.12 - 0.40 * many, there + 0.16 * (sum - 0.5));
    // Mostly thin enough to see the blue through, and white only where they are thickest.
    hides = mix(hides, hides * hides, 0.75);
    hides = mix(hides * 0.8, hides * 0.95, torn) * smoothstep(0.0, 0.16, way.y);
    return vec2(hides, 0.72 + 0.5 * sum);
}

// What is seen of the sky in a direction, with clouds. In `a` how much of the sun gets through them.
// Levels count from an image of 256 pixels all around; 0 is as sharp as it gets.
vec4 sky_look(Frame f, vec3 way, float level) {
    float lod = level < 1.0 ? level * 4.0 : level + 3.0;
    vec2 size = vec2(textureSize(sampler2D(textures[f.sky], samplers[SMOOTH_REPEAT]), int(ceil(lod))));
    vec4 seen = textureLod(sampler2D(textures[f.sky], samplers[SMOOTH_REPEAT]), sky_inside(sky_uv(way), size.y), lod);
    if (f.high.x > 0.0 && level < 3.0 && way.y > 0.0) {
        vec2 ice = high_look(f, way, level < 0.3 ? 6 : 3);
        // Sunlight goes through them, most of it straight on. Lower clouds are in front.
        vec3 white = mix(f.sun_above, vec3(luminance(f.sun_above)) * vec3(0.97, 1.0, 1.04), 0.8) * (0.13 * ice.y * (1.0 + 1.5 * pow(max(dot(way, f.sun), 0.0), 12.0)) * smoothstep(-0.12, 0.1, f.day_sun.y));
        seen.rgb = mix(seen.rgb, white, ice.x * seen.a * smoothstep(3.0, 1.0, level));
    }
    return seen;
}
// The sun itself, for eyes and mirrors. The moon is in night.glsl.
vec3 sun_look(Frame f, vec3 way, float open) {
    float edge = cos(max(f.sun_size, 0.004));
    if (f.night > 0.0) return vec3(0);
    return f.sun_color * 12.0 * smoothstep(edge - 0.000004, edge + 0.000008, dot(way, f.sun)) * smoothstep(-0.01, 0.02, f.sun.y) * open;
}
// How much sunlight clouds let through to a place. Matches skies.rs.
const int SHADE_SIZE = 256;
const float SHADE_CELL = 40.0, SHADE_HEIGHT = 1400.0;
float cloud_shade(Frame f, vec3 at) {
    if (f.cloud_shade == 0u) return 1.0;
    vec2 p = at.xz + f.sun.xz * ((SHADE_HEIGHT - at.y) / max(f.sun.y, 0.12));
    return textureLod(sampler2D(textures[f.cloud_shade], samplers[SMOOTH_REPEAT]), p / (float(SHADE_SIZE) * SHADE_CELL), 0.0).r;
}
vec3 sky_direction(vec2 uv) {
    float v = 1.0 - 2.0 * uv.y;
    float up = v * abs(v);
    float a = (uv.x - 0.5) * 2.0 * PI;
    float r = sqrt(max(1.0 - up * up, 0.0));
    return vec3(sin(a) * r, up, -cos(a) * r);
}

// To spare work, every second pixel of a row has rays in one frame, and the others in the next. `lane` counts those with some.
ivec2 spare_of(Frame f, ivec2 lane) { return (f.flags & SPARE) == 0u ? lane : ivec2(lane.x * 2 + int((uint(lane.y) + f.number) & 1u), lane.y); }
// The nearest pixel that has rays now.
ivec2 spare_near(Frame f, ivec2 p) { return (f.flags & SPARE) == 0u ? p : ivec2((p.x & ~1) + int((uint(p.y) + f.number) & 1u), p.y); }
