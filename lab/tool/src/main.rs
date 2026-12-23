//! Compiles the lab's lights with the bar's own wrapper, draws them, times them, and translates
//! them for WebGL 2.
//!
//!   tool glsl OUT_DIR
//!   tool shot KIND PARAMS.bin W H SCALE OUT.png      (KIND `aura` is the bar's own file)
//!   tool bench PARAMS_DIR W H SCALE
//!   tool listen "NAME OF THE SONG" OUT.json   (four numbers per moment, never the sound)

mod follow;
mod listen;

use std::{env, fs, path::PathBuf};

const AW: &str = "/home/theowl77/プロジェクト/AntiWebUI/src/anti-webui-wgpu/src";
const BAR: &str = "/home/theowl77/.config/shoji-bar-4/src/shaders/aura.wgsl";
const GLASS: &str = "/home/theowl77/.config/shoji-bar-4/src/shaders/liquid.wgsl";
const KINDS: [&str; 5] = ["lamps", "cover", "veil", "field", "water"];

fn lab() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// (name, type in WGSL, bytes)
fn fields(kind: &str) -> Vec<(String, String, usize)> {
    if kind == "aura" {
        return [("colors", "array<vec4<f32>, 4>", 64), ("beat", "vec4<f32>", 16), ("time", "f32", 4), ("level", "f32", 4), ("fade", "f32", 4)]
            .map(|(a, b, c)| (a.into(), b.into(), c)).to_vec();
    }
    if kind == "glass" {
        return [("rects", "array<vec4<f32>, 3>", 48), ("looks", "array<vec4<f32>, 3>", 48), ("glass", "vec4<f32>", 16), ("glass_alpha", "f32", 4), ("shadow", "f32", 4), ("stick", "f32", 4)]
            .map(|(a, b, c)| (a.into(), b.into(), c)).to_vec();
    }
    let v: Vec<Vec<serde_json::Value>> = serde_json::from_str(&fs::read_to_string(lab().join("params.json")).unwrap()).unwrap();
    v.iter().map(|f| {
        let n = f.get(2).and_then(|n| n.as_u64()).unwrap_or(1) as usize;
        let (ty, size) = match (f[1].as_str().unwrap(), n) {
            ("f32", _) => ("f32".to_owned(), 4),
            (_, 1) => ("vec4<f32>".to_owned(), 16),
            (_, n) => (format!("array<vec4<f32>, {n}>"), 16 * n),
        };
        (f[0].as_str().unwrap().to_owned(), ty, size)
    }).collect()
}

fn params_size(kind: &str) -> usize {
    fields(kind).iter().map(|f| f.2).sum::<usize>().next_multiple_of(16)
}

fn paint_of(kind: &str) -> String {
    if kind == "aura" {
        return fs::read_to_string(BAR).unwrap();
    }
    if kind == "glass" {
        return fs::read_to_string(GLASS).unwrap();
    }
    let read = |n: &str| fs::read_to_string(lab().join("shaders").join(format!("{n}.wgsl"))).unwrap();
    format!("{}\n{}", read("common"), read(kind))
}

/// As `compose` in the bar's toolkit does it.
fn compose(kind: &str, web: bool) -> String {
    let prelude = fs::read_to_string(format!("{AW}/custom_prelude.wgsl")).unwrap();
    let mut decl = String::from("struct Params {\n");
    for (i, (name, ty, _)) in fields(kind).iter().enumerate() {
        decl += &format!("    {}{name}: {ty},\n", if i == 0 { "@align(16) " } else { "" });
    }
    decl += "}\n";
    let entry = if web {
        decl += "@group(1) @binding(0) var<uniform> aw_params: Params;\n";
        "struct Where { size: vec2<f32>, corner: vec2<f32>, scale: f32, radius: f32, opacity: f32 }
@group(1) @binding(1) var<uniform> aw_where: Where;
@vertex fn aw_vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}
@fragment fn aw_fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    aw_box = AwBox(vec2<i32>(aw_where.size), vec4<i32>(0), vec4<i32>(0), vec4<f32>(0.0), aw_where.scale);
    params = aw_params;
    var f: Frag;
    f.px = vec2<f32>(at.x - aw_where.corner.x, aw_where.corner.y - at.y);
    f.ipx = vec2<i32>(floor(f.px));
    f.pixel = 1.0;
    let cover = aw_coverage(aw_rounded_box_distance(f.px, vec4<f32>(0.0, 0.0, aw_where.size), vec4<f32>(aw_where.radius)), 1.0);
    return paint(f) * (cover * aw_where.opacity);
}".to_owned()
    } else {
        decl += &format!("@group(1) @binding(0) var<uniform> aw_params: array<Params, {}>;\n", 16384 / params_size(kind));
        fs::read_to_string(format!("{AW}/custom_entry.wgsl")).unwrap()
    };
    format!("{prelude}{decl}var<private> params: Params;\n\n{}\n{entry}", paint_of(kind))
}

fn check(code: &str) -> (naga::Module, naga::valid::ModuleInfo) {
    let m = naga::front::wgsl::parse_str(code).unwrap_or_else(|e| panic!("{}", e.emit_to_string(code)));
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&m).unwrap_or_else(|e| panic!("{}", e.emit_to_string(code)));
    (m, info)
}

fn glsl(out: &str) {
    use naga::back::glsl;
    fs::create_dir_all(out).unwrap();
    for kind in KINDS.into_iter().chain(["glass"]) {
        check(&compose(kind, false));
        let code = compose(kind, true);
        let (m, info) = check(&code);
        for (stage, entry, ext) in [(naga::ShaderStage::Fragment, "aw_fs", "frag"), (naga::ShaderStage::Vertex, "aw_vs", "vert")] {
            let options = glsl::Options { version: glsl::Version::Embedded { version: 300, is_webgl: true }, writer_flags: glsl::WriterFlags::empty(), ..Default::default() };
            let pipe = glsl::PipelineOptions { shader_stage: stage, entry_point: entry.into(), multiview: None };
            let mut s = String::new();
            let mut w = glsl::Writer::new(&mut s, &m, &info, &options, &pipe, Default::default()).unwrap();
            w.write().unwrap();
            fs::write(format!("{out}/{kind}.{ext}"), s).unwrap();
        }
        println!("{kind}: ok, parameters {} bytes", params_size(kind));
    }
}

struct Gpu { device: wgpu::Device, queue: wgpu::Queue }

fn gpu() -> Gpu {
    let want = env::var("GPU").unwrap_or("Radeon".into());
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN));
    let adapter = adapters.into_iter().find(|a| a.get_info().name.contains(&want)).expect("no such GPU");
    eprintln!("on {}", adapter.get_info().name);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: wgpu::Features::TIMESTAMP_QUERY, ..Default::default()
    })).unwrap();
    Gpu { device, queue }
}

/// Draws `kind` `times` over each other, and gives the pixels and the milliseconds one takes.
fn draw(g: &Gpu, kind: &str, params: &[u8], (w, h): (u32, u32), scale: f32, times: u32) -> (Vec<u8>, f64) {
    let code = compose(kind, false);
    check(&code);
    let d = &g.device;
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(code.into()) });
    let entry = |binding, visibility| wgpu::BindGroupLayoutEntry { binding, visibility, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None };
    let lay = |v| d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[entry(0, v)] });
    let (l0, l1) = (lay(wgpu::ShaderStages::VERTEX), lay(wgpu::ShaderStages::FRAGMENT));
    let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&l0), Some(&l1)], immediate_size: 0 });
    let attributes = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Sint32x4, 7 => Sint32x4, 8 => Sint32x2, 9 => Float32x3, 10 => Uint32];
    let blend = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add };
    let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None, layout: Some(&layout),
        vertex: wgpu::VertexState { module: &module, entry_point: Some("aw_vs"), compilation_options: Default::default(), buffers: &[Some(wgpu::VertexBufferLayout { array_stride: 152, step_mode: wgpu::VertexStepMode::Instance, attributes: &attributes })] },
        primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
        depth_stencil: None, multisample: Default::default(),
        fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("aw_fs"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba8Unorm, blend: Some(wgpu::BlendState { color: blend, alpha: blend }), write_mask: wgpu::ColorWrites::ALL })] }),
        multiview_mask: None, cache: None,
    });
    let buffer = |data: &[u8], usage| { let b = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: data.len() as u64, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }); g.queue.write_buffer(&b, 0, data); b };
    let (fw, fh) = (w as f32, h as f32);
    let globals = buffer(bytemuck::cast_slice(&[fw, fh, 0.0f32, 0.0]), wgpu::BufferUsages::UNIFORM);
    let mut chunk = vec![0u8; 16384];
    chunk[..params.len()].copy_from_slice(params);
    let pbuf = buffer(&chunk, wgpu::BufferUsages::UNIFORM);
    let mut inst: Vec<u8> = Vec::new();
    let full = [0.0, 0.0, fw, fh];
    for v in [full, full, [0.0; 4], full, [0.0; 4], [0.0; 4]] { inst.extend_from_slice(bytemuck::cast_slice(&v)); }
    inst.extend_from_slice(bytemuck::cast_slice(&[0i32; 8]));
    inst.extend_from_slice(bytemuck::cast_slice(&[w as i32, h as i32]));
    inst.extend_from_slice(bytemuck::cast_slice(&[1.0f32, scale, 1.0]));
    inst.extend_from_slice(bytemuck::cast_slice(&[0u32]));
    let one = inst.clone();
    for _ in 1..times { inst.extend_from_slice(&one); }
    let ibuf = buffer(&inst, wgpu::BufferUsages::VERTEX);
    let bind = |l, b: &wgpu::Buffer| d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: l, entries: &[wgpu::BindGroupEntry { binding: 0, resource: b.as_entire_binding() }] });
    let (b0, b1) = (bind(&l0, &globals), bind(&l1, &pbuf));
    let tex = d.create_texture(&wgpu::TextureDescriptor { label: None, size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba8Unorm, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[] });
    let view = tex.create_view(&Default::default());
    let qs = d.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: 2 });
    let qb = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: 256, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let pad = (w * 4).next_multiple_of(256);
    let read = |size| d.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let (qr, pr) = (read(256), read((pad * h) as u64));
    let mut enc = d.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None,
            timestamp_writes: Some(wgpu::RenderPassTimestampWrites { query_set: &qs, beginning_of_pass_write_index: Some(0), end_of_pass_write_index: Some(1) }),
            occlusion_query_set: None, multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &b0, &[]);
        pass.set_bind_group(1, &b1, &[]);
        pass.set_vertex_buffer(0, ibuf.slice(..));
        pass.draw(0..4, 0..times);
    }
    enc.resolve_query_set(&qs, 0..2, &qb, 0);
    enc.copy_buffer_to_buffer(&qb, 0, &qr, 0, 256);
    enc.copy_texture_to_buffer(tex.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &pr, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pad), rows_per_image: None } }, tex.size());
    g.queue.submit([enc.finish()]);
    for b in [&qr, &pr] { b.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap()); }
    d.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let q = qr.slice(..).get_mapped_range().unwrap();
    let at = |i: usize| u64::from_le_bytes(q[i * 8..i * 8 + 8].try_into().unwrap());
    let ms = (at(1) - at(0)) as f64 * g.queue.get_timestamp_period() as f64 / 1e6 / times as f64;
    let data = pr.slice(..).get_mapped_range().unwrap();
    let mut px = Vec::new();
    for y in 0..h as usize { px.extend_from_slice(&data[y * pad as usize..][..w as usize * 4]); }
    (px, ms)
}

fn main() {
    let a: Vec<String> = env::args().skip(1).collect();
    match a[0].as_str() {
        "glsl" => glsl(&a[1]),
        "shot" => {
            let (w, h, s) = (a[3].parse().unwrap(), a[4].parse().unwrap(), a[5].parse().unwrap());
            let (px, _) = draw(&gpu(), &a[1], &fs::read(&a[2]).unwrap(), (w, h), s, 1);
            let mut e = png::Encoder::new(fs::File::create(&a[6]).unwrap(), w, h);
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            e.write_header().unwrap().write_image_data(&px).unwrap();
        }
        "bench" => {
            let (w, h, s): (u32, u32, f32) = (a[2].parse().unwrap(), a[3].parse().unwrap(), a[4].parse().unwrap());
            let g = gpu();
            for kind in ["aura"].into_iter().chain(KINDS) {
                let p = fs::read(format!("{}/{kind}.bin", a[1])).unwrap();
                let times = (60_000_000 / (w * h)).clamp(4, 400);
                let mut all: Vec<f64> = (0..12).map(|_| draw(&g, kind, &p, (w, h), s, times).1).collect();
                all.sort_by(f64::total_cmp);
                println!("{kind:6} {w}x{h}  {:.4} ms a picture (best {:.4})", all[6], all[0]);
            }
        }
        "follow" => follow::follow(&a[1], &a[2], a[3].parse().unwrap()),
        "listen" => listen::listen(&a[1], &a[2], a.get(3).map(String::as_str)),
        _ => panic!("glsl, shot, bench or listen"),
    }
}
