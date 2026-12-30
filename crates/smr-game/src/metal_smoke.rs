//! Self-contained rendering check that runs before game data discovery.
use macroquad::{miniquad as mq, prelude::*};

const SMOKE: &str = r#"
#include <metal_stdlib>
using namespace metal;
struct Input { float3 corner [[attribute(0)]]; float4 center [[attribute(1)]];
    float4 extent [[attribute(2)]]; float4 color [[attribute(3)]]; };
struct V { float4 pos [[position]]; float2 uv; float4 color; };
vertex V vertexShader(Input in [[stage_in]], constant float4x4& vp [[buffer(0)]]) {
    V v;
    v.pos = vp * float4(in.corner * in.extent.xyz + in.center.xyz, 1.);
    v.pos.z = .5 * (v.pos.z + v.pos.w);
    v.uv = in.corner.xy + .5;
    v.color = in.color;
    return v;
}
fragment float4 fragmentShader(V v [[stage_in]], texture2d<float> tex [[texture(0)]], sampler s [[sampler(0)]]) {
    float3 n = normalize(cross(dfdx(v.pos.xyz),dfdy(v.pos.xyz)));
    return float4(v.color.rgb * tex.sample(s,v.uv).rgb * (.70 + .30*abs(n.z)),1.);
}
"#;

pub async fn run() {
    use mq::{BufferSource as Data, BufferType as Kind, BufferUsage as Usage, VertexAttribute as Attr, VertexFormat as F};
    let corners: Vec<[f32; 3]> = (0..8).map(|i| [1, 2, 4].map(|bit| if i & bit != 0 { 0.5 } else { -0.5 })).collect();
    let mut indices = vec![0u32; 2];
    for [a, b, c, d] in [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]] {
        indices.extend([a, b, c, a, c, d]);
    }
    let (pipeline, bindings) = unsafe {
        let ctx = get_internal_gl().quad_context;
        assert_eq!(ctx.info().backend, mq::Backend::Metal);
        let shader = ctx
            .new_shader(
                mq::ShaderSource::Msl { program: SMOKE },
                mq::ShaderMeta {
                    images: vec!["surface".into()],
                    uniforms: mq::UniformBlockLayout { uniforms: vec![mq::UniformDesc::new("vp", mq::UniformType::Mat4)] },
                },
            )
            .unwrap();
        let pipeline = ctx.new_pipeline(
            &[mq::BufferLayout::default(), mq::BufferLayout { step_func: mq::VertexStep::PerInstance, ..Default::default() }],
            &[
                Attr::new("corner", F::Float3),
                Attr::with_buffer("center", F::Float4, 1),
                Attr::with_buffer("extent", F::Float4, 1),
                Attr::with_buffer("color", F::Float4, 1),
            ],
            shader,
            mq::PipelineParams { depth_test: mq::Comparison::LessOrEqual, depth_write: true, ..Default::default() },
        );
        let bindings = mq::Bindings {
            vertex_buffers: vec![
                ctx.new_buffer(Kind::VertexBuffer, Usage::Immutable, Data::slice(&corners)),
                ctx.new_buffer(Kind::VertexBuffer, Usage::Stream, Data::empty::<[f32; 12]>(128)),
            ],
            index_buffer: ctx.new_buffer(Kind::IndexBuffer, Usage::Immutable, Data::slice(&indices)),
            images: vec![ctx.new_texture_from_rgba8(
                2,
                2,
                &[255, 255, 255, 255, 221, 224, 225, 255, 230, 230, 230, 255, 255, 255, 255, 255],
            )],
        };
        (pipeline, bindings)
    };
    let mut paused = false;
    let mut phase = 0f32;
    let mut frames = 0;
    loop {
        if macroquad::input::is_mouse_button_pressed(MouseButton::Left) {
            paused = !paused;
        }
        if !paused {
            phase += macroquad::time::get_frame_time().min(0.05);
        }
        let w = screen_width();
        let h = screen_height();
        clear_background(Color::from_hex(0x132a37));
        let mut blocks = Vec::<[f32; 12]>::new();
        let mut block = |x, y, z, sx, sy, sz, color: u32| {
            let c = Color::from_hex(color);
            blocks.push([x, y, z, 1., sx, sy, sz, 1., c.r, c.g, c.b, 1.]);
        };
        block(0., 0., -0.5, 16., 5., 0.8, 0x377368);
        for i in -18..=18 {
            block(i as f32 * 0.42, 0., 0., 0.15, 1.6, 0.2, 0x815640);
        }
        for y in [-0.52, 0.52] {
            block(0., y, 0.16, 15.8, 0.12, 0.14, 0xbcd1d2);
        }
        let x = phase.sin() * 4.6;
        block(x, 0., 0.8, 2.1, 1.25, 0.86, 0xe85536);
        block(x - 0.6, 0., 1.46, 0.92, 1.25, 0.68, 0xffb344);
        block(x - 0.6, 0., 1.86, 1.13, 1.45, 0.16, 0x243844);
        block(x + 0.63, 0., 1.53, 0.35, 0.35, 0.6, 0x243844);
        block(x - 2.15, 0., 0.86, 1.8, 1.25, 0.9, 0x5ca9d0);
        for offset in [-2.8, -1.56, -0.65, 0.65] {
            block(x + offset, 0., 0.36, 0.45, 1.38, 0.41, 0x243844);
        }
        let view = Mat4::look_at_rh(vec3(6., -14., 10.), Vec3::ZERO, Vec3::Z);
        let vp = Mat4::perspective_rh_gl(0.72, w / h, 0.1, 80.) * view;
        unsafe {
            let mut gl = get_internal_gl();
            gl.flush();
            let ctx = gl.quad_context;
            ctx.buffer_update(bindings.vertex_buffers[1], Data::slice(&blocks));
            ctx.begin_default_pass(mq::PassAction::clear_color(0.08, 0.17, 0.22, 1.));
            ctx.apply_pipeline(&pipeline);
            ctx.apply_bindings(&bindings);
            ctx.apply_uniforms(mq::UniformsSource::table(&vp));
            ctx.draw(2, 36, blocks.len() as i32);
            ctx.end_render_pass();
        }
        draw_text("Railroads   /   Native Metal", 32., 54., 32., WHITE);
        draw_text(if paused { "Paused  /  Tap to run" } else { "Running  /  Tap to pause" }, 32., h - 32., 24., WHITE);
        macroquad::window::next_frame().await;
        frames += 1;
        if frames == 3 {
            eprintln!("Metal smoke: rendered {} textured instances and overlay", blocks.len());
        }
        #[cfg(target_os = "macos")]
        if frames == 60 && std::env::args().any(|a| a == "--exit-after-smoke") {
            return;
        }
    }
}
