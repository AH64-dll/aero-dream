//! Benchmarks `aero-paint` (512/1024) and renders all 42 materials on sphere + wall (sun/shade).
use aero_codec::{encode_png_rgba8, RgbaImage};
use aero_gpu::{Format, Gpu, Image, ImageDesc, Memory, Options, Pass, Pipeline, Prefer, RasterDesc, Shader, Stage, Target};
use aero_jobs::Pool;
use aero_paint::{pack_bc, paint, paint_named, paint_with_mips, MatKind};
use aero_render::{Picture, Renderer, Scene};
use aero_shader::{compile, Options as ShOpts, Stage as ShStage};
use aero_world::World;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

const PBR_VERT: &str = r#"#version 460
#include "aero.glsl"
layout(location = 0) out vec2 out_uv;
void main() {
    vec2 p[3] = vec2[3](vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    gl_Position = vec4(p[gl_VertexIndex], 0.5, 1.0);
    out_uv = p[gl_VertexIndex] * 0.5 + 0.5;
}
"#;

const PBR_FRAG: &str = r#"#version 460
#include "aero.glsl"
layout(push_constant, scalar) uniform Pc {
    uint tex_albedo;
    uint tex_normal;
    uint tex_orm;
    uint tex_emit;
    float time;
    float tile_wall;
    vec2 pad;
} pc;
layout(location = 0) in vec2 in_uv;
layout(location = 0) out vec4 out_color;

vec3 fresnel_schlick(float c, vec3 f0) { return f0 + (1.0 - f0) * pow(clamp(1.0 - c, 0.0, 1.0), 5.0); }
float dist_ggx(vec3 n, vec3 h, float r) {
    float a = r * r;
    float a2 = a * a;
    float nh = max(dot(n, h), 0.0);
    float d = nh * nh * (a2 - 1.0) + 1.0;
    return a2 / max(PI * d * d, 1e-5);
}
float geom_smith(float nl, float nv, float r) {
    float k = (r + 1.0) * (r + 1.0) * 0.125;
    float gl = nl / (nl * (1.0 - k) + k);
    float gv = nv / (nv * (1.0 - k) + k);
    return gl * gv;
}

vec3 shade_pbr(vec3 n, vec3 v, vec3 l, vec3 l_col, vec3 sky_col, vec3 gnd_col, vec3 albedo, float rough, float metal, float ao, float emit, bool shadow) {
    rough = clamp(rough, 0.05, 1.0);
    vec3 f0 = mix(vec3(0.04), albedo, metal);
    float nv = max(dot(n, v), 1e-4);
    float nl = max(dot(n, l), 0.0);
    vec3 h = normalize(v + l);
    float d = dist_ggx(n, h, rough);
    float g = geom_smith(nl, nv, rough);
    vec3 f = fresnel_schlick(max(dot(h, v), 0.0), f0);
    vec3 spec = (d * g * f) / max(4.0 * nv * nl, 1e-4);
    vec3 kd = (vec3(1.0) - f) * (1.0 - metal);
    vec3 sun = shadow ? vec3(0.0) : (kd * albedo / PI + spec) * l_col * nl;
    // Smooth outdoor sky/ground hemisphere with continuous horizon (no flat-wall discontinuity).
    vec3 r_dir = reflect(-v, n);
    float up = smoothstep(-0.28, 0.28, r_dir.y);
    float hband = exp(-r_dir.y * r_dir.y * 12.0);
    vec3 sky_env = mix(vec3(0.46, 0.62, 0.90), vec3(0.18, 0.32, 0.66), clamp(r_dir.y, 0.0, 1.0));
    vec3 gnd_env = mix(vec3(0.18, 0.16, 0.14), vec3(0.06, 0.055, 0.05), clamp(-r_dir.y, 0.0, 1.0));
    vec3 env_raw = mix(gnd_env, sky_env, up) + vec3(0.24, 0.22, 0.19) * hband;
    vec3 env_avg = vec3(0.28, 0.32, 0.40);
    vec3 env_spec = mix(env_raw, env_avg, rough * rough) * (1.0 - rough * 0.45);
    float sun_glint = pow(max(dot(r_dir, l), 0.0), mix(180.0, 4.0, rough * rough)) * (shadow ? 0.0 : 1.0);
    env_spec += l_col * sun_glint * mix(0.45, 0.04, rough);
    vec3 f_env = fresnel_schlick(nv, f0);
    vec3 env_diff = mix(gnd_col, sky_col, n.y * 0.5 + 0.5) * (1.0 - metal) * albedo * 0.42;
    vec3 amb = (env_diff + env_spec * f_env) * ao;
    vec3 em = albedo * emit * 3.8;
    return sun + amb + em;
}

vec3 aces(vec3 x) {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0);
}

void main() {
    // Left half: lit sphere (top sun / bottom-right shadow rim). Right half: 4x4-tiled wall split sun/shade.
    vec2 uv = in_uv;
    vec3 l_dir = normalize(vec3(0.58, 0.62, 0.53));
    vec3 sun_col = vec3(3.1, 2.85, 2.45);
    vec3 sky_col = vec3(0.55, 0.72, 1.05);
    vec3 gnd_col = vec3(0.26, 0.22, 0.18);
    vec3 col;
    if (uv.x < 0.5) {
        vec2 p = vec2((uv.x * 2.0 - 0.5) * 2.0, (uv.y - 0.5) * 2.0);
        p.x *= 1.05;
        float r2 = dot(p, p);
        if (r2 > 0.72 * 0.72) {
            float bg = mix(0.11, 0.18, uv.y);
            col = vec3(bg, bg * 1.04, bg * 1.12);
        } else {
            float z = sqrt(0.72 * 0.72 - r2);
            vec3 n_geom = normalize(vec3(p.x, -p.y, z));
            vec3 t = normalize(vec3(n_geom.z, 0.0, -n_geom.x + 1e-4));
            vec3 b = cross(n_geom, t);
            vec2 suv = vec2(atan(n_geom.x, n_geom.z) / (2.0 * PI) + 0.5, acos(clamp(n_geom.y, -1.0, 1.0)) / PI);
            suv *= vec2(2.0, 1.0);
            vec3 alb = look_level(pc.tex_albedo, SMOOTH_REPEAT, suv, 0.0).rgb;
            vec3 tn = look_level(pc.tex_normal, SMOOTH_REPEAT, suv, 0.0).rgb * 2.0 - 1.0;
            vec3 orm = look_level(pc.tex_orm, SMOOTH_REPEAT, suv, 0.0).rgb;
            float em = look_level(pc.tex_emit, SMOOTH_REPEAT, suv, 0.0).r;
            vec3 n = normalize(t * tn.x + b * tn.y + n_geom * max(tn.z, 0.15));
            col = shade_pbr(n, vec3(0.0, 0.0, 1.0), l_dir, sun_col, sky_col, gnd_col, alb, orm.g, orm.b, orm.r, em, false);
        }
    } else {
        // Right half: wall tiled 4x4, diagonal shadow mask across lower-right corner.
        vec2 wuv = vec2((uv.x - 0.5) * 2.0, uv.y) * pc.tile_wall;
        vec3 alb = look_level(pc.tex_albedo, SMOOTH_REPEAT, wuv, 0.0).rgb;
        vec3 tn = look_level(pc.tex_normal, SMOOTH_REPEAT, wuv, 0.0).rgb * 2.0 - 1.0;
        vec3 orm = look_level(pc.tex_orm, SMOOTH_REPEAT, wuv, 0.0).rgb;
        float em = look_level(pc.tex_emit, SMOOTH_REPEAT, wuv, 0.0).r;
        vec3 n = normalize(vec3(tn.x, tn.y, max(tn.z, 0.15)));
        bool in_shade = ((uv.x - 0.5) * 2.0 + uv.y) > 1.18;
        col = shade_pbr(n, vec3(0.0, 0.0, 1.0), l_dir, sun_col, sky_col, gnd_col, alb, orm.g, orm.b, orm.r, em, in_shade);
    }
    out_color = vec4(aces(col * 0.9), 1.0);
}
"#;

fn out_dir() -> PathBuf {
    let d = PathBuf::from("target/interface/out");
    let _ = fs::create_dir_all(&d);
    d
}

fn read_rgba(gpu: &mut Gpu, img: &Image) -> Vec<u8> {
    let [w, h] = img.size();
    let rb = gpu.buffer((w * h * 4) as u64, Memory::Readback).expect("rb");
    gpu.now(|c| { c.read_image(img, &rb); Ok(()) }).expect("read");
    let out = rb.read::<u8>(0, (w * h * 4) as usize);
    gpu.destroy_buffer(&rb);
    out
}

fn blit(sheet: &mut [u8], sw: u32, dx: u32, dy: u32, src: &[u8], w: u32, h: u32) {
    for y in 0..h {
        let s = (y * w * 4) as usize;
        let d = (((dy + y) * sw + dx) * 4) as usize;
        sheet[d..d + (w * 4) as usize].copy_from_slice(&src[s..s + (w * 4) as usize]);
    }
}

fn save_png(name: &str, w: u32, h: u32, pixels: Vec<u8>) {
    let path = out_dir().join(name);
    let png = encode_png_rgba8(&RgbaImage { width: w, height: h, pixels }).expect("png");
    fs::write(&path, png).expect("write");
}

fn make_pbr_pipe(gpu: &Gpu) -> Pipeline {
    let inc = |p: &str, _: &str, _: bool| -> Result<String, String> {
        if p == "aero.glsl" { Ok(aero_shader::AERO_GLSL.into()) } else { Err(p.into()) }
    };
    let vs = compile(PBR_VERT, "pbr.vert", ShStage::Vertex, &ShOpts::default(), Some(&inc)).expect("vs");
    let fs = compile(PBR_FRAG, "pbr.frag", ShStage::Fragment, &ShOpts::default(), Some(&inc)).expect("fs");
    aero_shader::validate(&vs.spirv).expect("val vs");
    aero_shader::validate(&fs.spirv).expect("val fs");
    gpu.raster(&RasterDesc {
        shaders: &[Shader { stage: Stage::Vertex, code: &vs.spirv }, Shader { stage: Stage::Fragment, code: &fs.spirv }],
        colors: &[Format::Rgba8Srgb],
        ..Default::default()
    })
    .expect("pipe")
}

fn main() {
    let pool8 = Pool::new(8);
    let pool1 = Pool::new(1);

    // Benchmarks (512^2 and 1024^2 on 8 threads + determinism check).
    let _ = paint("oak", 256, &pool8).unwrap(); // warm thread pool
    let mut t512 = Vec::new();
    let mut t1024 = Vec::new();
    for recipe in ["oak planks=6 wear=0.4 | wet 0.3", "clay brick rows=10 cols=4", "cobbles", "granite", "lava"] {
        let s0 = Instant::now();
        let _ = paint(recipe, 512, &pool8).unwrap();
        t512.push(s0.elapsed().as_secs_f32() * 1000.0);
        let s1 = Instant::now();
        let _ = paint(recipe, 1024, &pool8).unwrap();
        t1024.push(s1.elapsed().as_secs_f32() * 1000.0);
    }
    let avg512: f32 = t512.iter().sum::<f32>() / t512.len() as f32;
    let avg1024: f32 = t1024.iter().sum::<f32>() / t1024.len() as f32;
    println!("aero-paint 512^2 (8T): avg={avg512:.2} ms  samples={t512:.1?}");
    println!("aero-paint 1024^2 (8T): avg={avg1024:.2} ms  samples={t1024:.1?}");
    let a = paint("mix brick moss by height | wet 0.3", 256, &pool1).unwrap();
    let b = paint("mix brick moss by height | wet 0.3", 256, &pool8).unwrap();
    assert_eq!(a.base_color.pixels, b.base_color.pixels, "1T vs 8T albedo mismatch!");
    assert_eq!(a.normal.pixels, b.normal.pixels, "1T vs 8T normal mismatch!");
    let (_, mips) = paint_with_mips("oak planks=6 wear=0.4 | wet 0.3", 256, &pool8).unwrap();
    let bc_t0 = Instant::now();
    let packed = pack_bc(&mips, &pool8).unwrap();
    println!("BC7+BC5 pack 256^2 full mips: {:.1} ms (albedo={} B, normal={} B, orm={} B)",
        bc_t0.elapsed().as_secs_f32() * 1000.0,
        packed.base_color_bc7[0].len(), packed.normal_bc5[0].len(), packed.orm_bc7[0].len());

    // Render all 42 materials (256x128 tile = sphere left + 4x4 wall right) into 3 sheets (14 each: 2x7 grid).
    let mut gpu = Gpu::new(&Options { prefer: Prefer::Fast, validate: false, ..Default::default() }).expect("gpu");
    let pipe = make_pbr_pipe(&gpu);
    let (tw, th) = (320u32, 160u32);
    let target = gpu.image(&ImageDesc { width: tw, height: th, format: Format::Rgba8Srgb, target: true, ..Default::default() }).expect("tgt");
    let mut sheets = [vec![0u8; (tw * 2 * th * 7 * 4) as usize], vec![0u8; (tw * 2 * th * 7 * 4) as usize], vec![0u8; (tw * 2 * th * 7 * 4) as usize]];

    for (idx, &kind) in MatKind::ALL.iter().enumerate() {
        let maps = paint_named(kind, 256, 7 + idx as u32, &pool8).expect("mat");
        let ia = gpu.image(&ImageDesc { width: 256, height: 256, format: Format::Rgba8Srgb, ..Default::default() }).unwrap();
        let ino = gpu.image(&ImageDesc { width: 256, height: 256, format: Format::Rgba8, ..Default::default() }).unwrap();
        let io = gpu.image(&ImageDesc { width: 256, height: 256, format: Format::Rgba8, ..Default::default() }).unwrap();
        let ie = gpu.image(&ImageDesc { width: 256, height: 256, format: Format::R8, ..Default::default() }).unwrap();
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct Pc { a: u32, n: u32, o: u32, e: u32, t: f32, tile: f32, pad: [f32; 2] }
        let pc = Pc { a: ia.texture, n: ino.texture, o: io.texture, e: ie.texture, t: 0.0, tile: 4.0, pad: [0.0; 2] };
        gpu.now(|c| {
            c.write_image(&ia, 0, 0, &maps.base_color.pixels)?;
            c.write_image(&ino, 0, 0, &maps.normal.pixels)?;
            c.write_image(&io, 0, 0, &maps.orm.pixels)?;
            c.write_image(&ie, 0, 0, &maps.emissive)?;
            c.barrier(aero_gpu::Commands::COPY, aero_gpu::Commands::RASTER);
            c.begin(&Pass { colors: &[Target::clear(&target, [0.0, 0.0, 0.0, 1.0])], ..Default::default() });
            c.draw(&pipe, &pc, 3, 1);
            c.end();
            Ok(())
        }).unwrap();
        let px = read_rgba(&mut gpu, &target);
        let sheet_i = idx / 14;
        let local = idx % 14;
        blit(&mut sheets[sheet_i], tw * 2, (local as u32 % 2) * tw, (local as u32 / 2) * th, &px, tw, th);
        gpu.destroy_image(&ia);
        gpu.destroy_image(&ino);
        gpu.destroy_image(&io);
        gpu.destroy_image(&ie);
    }
    for (i, s) in sheets.into_iter().enumerate() {
        save_png(&format!("paint_sheet_{}.png", i + 1), tw * 2, th * 7, s);
    }
    gpu.destroy_image(&target);
    gpu.destroy_pipeline(pipe);

    // Also render a showcase hero with aero-render's Picture (albedo PNGs loaded by aero-render!).
    let hero_dir = out_dir().join("hero_assets");
    let _ = fs::create_dir_all(&hero_dir);
    for (fname, rec) in [
        ("brick.png", "clay brick rows=10 cols=4 | moss 0.25"),
        ("oak.png", "oak planks=6 wear=0.35 | wet 0.25"),
        ("gold.png", "gold | wear 0.2"),
        ("cobbles.png", "cobbles | wet 0.35"),
        ("marble.png", "marble"),
    ] {
        let m = paint(rec, 256, &pool8).unwrap();
        let png = encode_png_rgba8(&m.base_color).unwrap();
        fs::write(hero_dir.join(fname), png).unwrap();
    }
    let mut renderer = Renderer::new(&mut gpu, Path::new("shaders")).expect("renderer");
    renderer.library = aero_render::Library::open(&hero_dir);
    let mut world = World::new();
    for sch in aero_script::engine_schemas() { world.define(sch).unwrap(); }
    let cmds = "
add floor place scale=30,1,30 model shape=plane material=floor_m
add floor_m material image=cobbles.png repeat=8,8 roughness=0.45
add wall_m material image=brick.png repeat=3,2 roughness=0.82
add oak_m material image=oak.png repeat=2,2 roughness=0.55
add marble_m material image=marble.png repeat=2,2 roughness=0.18
add gold_m material image=gold.png metal=1 roughness=0.18
add wall place position=0,1.6,-3.5 scale=8,3.2,0.4 model shape=box material=wall_m
add s1 place position=-2.2,0.85,0 scale=1.7,1.7,1.7 model shape=sphere material=oak_m
add s2 place position=0,0.85,0 scale=1.7,1.7,1.7 model shape=sphere material=marble_m
add s3 place position=2.2,0.85,0 scale=1.7,1.7,1.7 model shape=sphere material=gold_m
add eye place position=0.0,2.2,6.2 rotation=12,0 camera angle=0.85
add sky sky hour=15.5 clouds=0.45
";
    let mut desk = aero_live::Desk::new();
    struct St(World);
    impl aero_live::Engine for St {
        fn world(&mut self) -> &mut World { &mut self.0 }
        fn simulate(&mut self, w: World, _: u32) -> Result<World, String> { Ok(w) }
        fn command(&mut self, _: &str, _: &str, _: &[String]) -> Option<aero_live::Reply> { None }
        fn commands(&self) -> Vec<(&'static str, bool, &'static str)> { Vec::new() }
    }
    let mut st = St(world);
    desk.take(0, "p", aero_live::Role::Builder, cmds);
    let _ = desk.work(&mut st);
    let mut scene = Scene::new();
    scene.update(&st.0, 1.0 / 60.0);
    let pic = Picture::take(&mut gpu, &mut renderer, &scene, &scene.eye(None, 1.0), [960, 540]).expect("picture");
    save_png("paint_aero_render.png", pic.width, pic.height, pic.pixels);
    renderer.destroy(&mut gpu);
    println!("Wrote paint_sheet_1..3.png + paint_aero_render.png to target/interface/out/");
}
