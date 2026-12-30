#![allow(non_snake_case)]

use crate::native::apple::{
    apple_util::{self, msg_send_},
    frameworks::*,
};

use super::*;

// https://developer.apple.com/metal/Metal-Feature-Set-Tables.pdf
const MAX_UNIFORM_BUFFER_SIZE: u64 = 4 * 1024 * 1024;
const NUM_INFLIGHT_FRAMES: usize = 3;
#[cfg(any(target_os = "macos", all(target_os = "ios", target_arch = "x86_64")))]
const UNIFORM_BUFFER_ALIGN: u64 = 256;
#[cfg(all(target_os = "ios", not(target_arch = "x86_64")))]
const UNIFORM_BUFFER_ALIGN: u64 = 16;

impl From<VertexFormat> for MTLVertexFormat {
    fn from(vf: VertexFormat) -> Self {
        match vf {
            VertexFormat::Float1 => MTLVertexFormat::Float,
            VertexFormat::Float2 => MTLVertexFormat::Float2,
            VertexFormat::Float3 => MTLVertexFormat::Float3,
            VertexFormat::Float4 => MTLVertexFormat::Float4,
            VertexFormat::Byte1 => MTLVertexFormat::UChar,
            VertexFormat::Byte2 => MTLVertexFormat::UChar2,
            VertexFormat::Byte3 => MTLVertexFormat::UChar3,
            VertexFormat::Byte4 => MTLVertexFormat::UChar4,
            VertexFormat::Short1 => MTLVertexFormat::Short,
            VertexFormat::Short2 => MTLVertexFormat::Short2,
            VertexFormat::Short3 => MTLVertexFormat::Short3,
            VertexFormat::Short4 => MTLVertexFormat::Short4,
            VertexFormat::Int1 => MTLVertexFormat::Int,
            VertexFormat::Int2 => MTLVertexFormat::Int2,
            VertexFormat::Int3 => MTLVertexFormat::Int3,
            VertexFormat::Int4 => MTLVertexFormat::Int4,
            VertexFormat::Mat4 => MTLVertexFormat::Float4,
        }
    }
}

impl From<UniformType> for MTLVertexFormat {
    fn from(ut: UniformType) -> Self {
        match ut {
            UniformType::Float1 => MTLVertexFormat::Float,
            UniformType::Float2 => MTLVertexFormat::Float2,
            UniformType::Float3 => MTLVertexFormat::Float3,
            UniformType::Float4 => MTLVertexFormat::Float4,
            UniformType::Int1 => MTLVertexFormat::Int,
            UniformType::Int2 => MTLVertexFormat::Int2,
            UniformType::Int3 => MTLVertexFormat::Int3,
            UniformType::Int4 => MTLVertexFormat::Int4,
            UniformType::Mat4 => MTLVertexFormat::Float4,
        }
    }
}

impl From<Comparison> for MTLCompareFunction {
    fn from(cmp: Comparison) -> Self {
        match cmp {
            Comparison::Never => MTLCompareFunction::Never,
            Comparison::Less => MTLCompareFunction::Less,
            Comparison::LessOrEqual => MTLCompareFunction::LessEqual,
            Comparison::Greater => MTLCompareFunction::Greater,
            Comparison::GreaterOrEqual => MTLCompareFunction::GreaterEqual,
            Comparison::Equal => MTLCompareFunction::Equal,
            Comparison::NotEqual => MTLCompareFunction::NotEqual,
            Comparison::Always => MTLCompareFunction::Always,
        }
    }
}

impl From<BlendFactor> for MTLBlendFactor {
    fn from(factor: BlendFactor) -> Self {
        match factor {
            BlendFactor::Zero => MTLBlendFactor::Zero,
            BlendFactor::One => MTLBlendFactor::One,
            BlendFactor::Value(BlendValue::SourceColor) => MTLBlendFactor::SourceColor,
            BlendFactor::Value(BlendValue::SourceAlpha) => MTLBlendFactor::SourceAlpha,
            BlendFactor::Value(BlendValue::DestinationColor) => MTLBlendFactor::DestinationColor,
            BlendFactor::Value(BlendValue::DestinationAlpha) => MTLBlendFactor::DestinationAlpha,
            BlendFactor::OneMinusValue(BlendValue::SourceColor) => MTLBlendFactor::OneMinusSourceColor,
            BlendFactor::OneMinusValue(BlendValue::SourceAlpha) => MTLBlendFactor::OneMinusSourceAlpha,
            BlendFactor::OneMinusValue(BlendValue::DestinationColor) => MTLBlendFactor::OneMinusDestinationColor,
            BlendFactor::OneMinusValue(BlendValue::DestinationAlpha) => MTLBlendFactor::OneMinusDestinationAlpha,
            BlendFactor::SourceAlphaSaturate => MTLBlendFactor::SourceAlphaSaturated,
        }
    }
}

// impl From<StencilOp> for MTLStencilOperation {
//     fn from(op: StencilOp) -> Self {
//         match op {
//             StencilOp::Keep => MTLStencilOperation::Keep,
//             StencilOp::Zero => MTLStencilOperation::Zero,
//             StencilOp::Replace => MTLStencilOperation::Replace,
//             StencilOp::IncrementClamp => MTLStencilOperation::IncrementClamp,
//             StencilOp::DecrementClamp => MTLStencilOperation::DecrementClamp,
//             StencilOp::Invert => MTLStencilOperation::Invert,
//             StencilOp::IncrementWrap => MTLStencilOperation::IncrementWrap,
//             StencilOp::DecrementWrap => MTLStencilOperation::DecrementWrap,
//         }
//     }
// }

impl From<Equation> for MTLBlendOperation {
    fn from(cf: Equation) -> Self {
        match cf {
            Equation::Add => MTLBlendOperation::Add,
            Equation::Subtract => MTLBlendOperation::Subtract,
            Equation::ReverseSubtract => MTLBlendOperation::ReverseSubtract,
        }
    }
}

impl From<CompareFunc> for MTLCompareFunction {
    fn from(cf: CompareFunc) -> Self {
        match cf {
            CompareFunc::Always => MTLCompareFunction::Always,
            CompareFunc::Never => MTLCompareFunction::Never,
            CompareFunc::Less => MTLCompareFunction::Less,
            CompareFunc::Equal => MTLCompareFunction::Equal,
            CompareFunc::LessOrEqual => MTLCompareFunction::LessEqual,
            CompareFunc::Greater => MTLCompareFunction::Greater,
            CompareFunc::NotEqual => MTLCompareFunction::NotEqual,
            CompareFunc::GreaterOrEqual => MTLCompareFunction::GreaterEqual,
        }
    }
}

impl From<VertexStep> for MTLVertexStepFunction {
    fn from(vs: VertexStep) -> Self {
        match vs {
            VertexStep::PerVertex => MTLVertexStepFunction::PerVertex,
            VertexStep::PerInstance => MTLVertexStepFunction::PerInstance,
        }
    }
}

impl From<PrimitiveType> for MTLPrimitiveType {
    fn from(primitive_type: PrimitiveType) -> Self {
        match primitive_type {
            PrimitiveType::Triangles => MTLPrimitiveType::Triangle,
            PrimitiveType::Lines => MTLPrimitiveType::Line,
            PrimitiveType::Points => MTLPrimitiveType::Point,
        }
    }
}

impl From<TextureFormat> for MTLPixelFormat {
    fn from(format: TextureFormat) -> Self {
        match format {
            TextureFormat::RGBA8 => MTLPixelFormat::RGBA8Unorm,
            // The backend uses depth tests only. Keep stencil out of tile memory.
            TextureFormat::Depth => MTLPixelFormat::Depth32Float,
            TextureFormat::RGBA16F => MTLPixelFormat::RGBA16Float,
            _ => todo!(),
        }
    }
}

#[inline]
fn roundup_ub_buffer(current_buffer: u64) -> u64 {
    ((current_buffer) + ((UNIFORM_BUFFER_ALIGN) - 1)) & !((UNIFORM_BUFFER_ALIGN) - 1)
}

// A binding must fit wholly within one page. Only the last page in
// use is advanced. Pages are reused when this frame slot retires.
fn uniform_slice(cursor: u64, size: u64) -> (usize, u64, u64) {
    let offset = cursor % MAX_UNIFORM_BUFFER_SIZE;
    let start = if offset + size > MAX_UNIFORM_BUFFER_SIZE {
        cursor + MAX_UNIFORM_BUFFER_SIZE - offset
    } else {
        cursor
    };
    ((start / MAX_UNIFORM_BUFFER_SIZE) as usize, start % MAX_UNIFORM_BUFFER_SIZE, roundup_ub_buffer(start + size))
}

#[test]
fn uniform_slices_cross_pages_without_splitting_a_binding() {
    let page = MAX_UNIFORM_BUFFER_SIZE;
    let align = UNIFORM_BUFFER_ALIGN;
    assert_eq!(uniform_slice(0, 7), (0, 0, align));
    assert_eq!(uniform_slice(page - align, align), (0, page - align, page));
    assert_eq!(uniform_slice(page, 7), (1, 0, page + align));
    assert_eq!(uniform_slice(page - align, align + 1), (1, 0, page + 2 * align));
    assert_eq!(uniform_slice(page + align, page), (2, 0, 3 * page));
}

// Each immutable mesh has exactly one allocation. Updates replace storage so
// encoded draws can keep their previous bytes until their command buffer retires.
struct Buffer {
    raw: ObjcId,
    stream: bool,
    offset: usize,
    size: usize,
    element_size: usize,
}

#[repr(C)]
#[derive(Copy, Clone)]
struct Viewport {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    near: f64,
    far: f64,
}

#[derive(Debug)]
struct ShaderInternal {
    vertex_function: ObjcId,
    fragment_function: ObjcId,
    //uniforms: Vec<ShaderUniform>,
    // the distance, in bytes, between two uniforms in uniforms buffer
    //stride: u64,
}

struct RenderPassInternal {
    render_pass_desc: ObjcId,
    texture: Vec<TextureId>,
    depth: TextureId,
    owns_depth: bool,
    samples: u64,
}

#[derive(Clone, Debug)]
struct PipelineInternal {
    descriptor: ObjcId,
    states: [ObjcId; 4],
    depth_stencil_state: ObjcId,
    //layout: Vec<BufferLayout>,
    //attributes: Vec<VertexAttributeInternal>,
    _shader: ShaderId,
    cull: u64,
    winding: u64,
}

#[derive(Clone, Copy)]
struct Texture {
    texture: ObjcId,
    sampler: ObjcId,
    sampler_descriptor: ObjcId,
    params: TextureParams,
}
struct Textures(Vec<Texture>);

impl Textures {
    fn get(&self, texture: TextureId) -> Texture {
        match texture.0 {
            TextureIdInner::Raw(RawId::Metal(_texture)) => unimplemented!(),
            TextureIdInner::Raw(RawId::OpenGl(_)) => panic!("Gl texture in Metal context!"),
            TextureIdInner::Managed(texture) => self.0[texture],
        }
    }

    fn get_mut(&mut self, texture: TextureId) -> &mut Texture {
        match texture.0 {
            TextureIdInner::Raw(RawId::Metal(_texture)) => unimplemented!(),
            TextureIdInner::Raw(RawId::OpenGl(_)) => panic!("Gl texture in Metal context!"),
            TextureIdInner::Managed(texture) => &mut self.0[texture],
        }
    }
}
#[cfg(target_os = "ios")]
#[derive(Default)]
struct FrameCounters {
    passes: u64,
    upload_bytes: u64,
}

#[cfg(target_os = "macos")]
pub struct TriangleScene {
    raw: ObjcId,
    build: ObjcId,
}

#[cfg(target_os = "macos")]
impl TriangleScene {
    /// None while encoding or executing. The render queue may only read
    /// the structure after the independent build queue has finished.
    pub fn poll(&mut self) -> Option<bool> {
        unsafe {
            if self.build.is_null() { return Some(true); }
            let status: usize = msg_send![self.build, status];
            match status {
                4 => { // MTLCommandBufferStatusCompleted
                    let () = msg_send![self.build, release];
                    self.build = nil;
                    Some(true)
                }
                5 => Some(false), // MTLCommandBufferStatusError
                _ => None,
            }
        }
    }
}

#[cfg(target_os = "macos")]
impl Drop for TriangleScene {
    fn drop(&mut self) {
        unsafe {
            if !self.build.is_null() { let () = msg_send![self.build, release]; }
            let () = msg_send![self.raw, release];
        }
    }
}

pub struct MetalContext {
    #[cfg(target_os = "ios")]
    counters: Option<FrameCounters>,
    buffers: Vec<Buffer>,
    shaders: Vec<ShaderInternal>,
    pipelines: Vec<PipelineInternal>,
    textures: Textures,
    passes: Vec<RenderPassInternal>,
    command_queue: ObjcId,
    command_buffer: Option<ObjcId>,
    render_encoder: Option<ObjcId>,
    // A logical pass may finish before the tile contents need to be stored.
    target: Option<RenderPass>,
    pending_encoder: Option<ObjcId>,
    // Command buffer and blit encoder for late CPU texture uploads.
    pending_mips: Option<(ObjcId, ObjcId)>,
    // Macroquad clears the window before any offscreen cameras. A later
    // opaque pass usually replaces that clear without ever reading it.
    window_clear: Option<(f32, f32, f32, f32)>,
    view: ObjcId,
    device: ObjcId,
    current_frame_index: usize,
    uniform_buffers: [Vec<ObjcId>; NUM_INFLIGHT_FRAMES],
    // cached index_buffer from apply_bindings
    index_buffer: Option<(ObjcId, usize, usize)>,
    // Append-only storage for short-lived geometry. Each logical buffer
    // retains its slice's backing allocation until its next update.
    stream: ObjcId,
    stream_end: usize,
    bound_images: [(ObjcId, ObjcId); 16],
    // The same physical encoder can span several logical passes.
    bound_uniforms: ObjcId,
    bound_vertices: [(ObjcId, usize); 2],
    viewport: Option<[i32; 4]>,
    scissor: Option<[i32; 4]>,
    target_size: (i32, i32),
    submitted: [ObjcId; NUM_INFLIGHT_FRAMES],
    // cached pipeline from apply_pipeline
    current_pipeline: Option<Pipeline>,
    current_ub_offset: u64,
}

impl Default for MetalContext {
    fn default() -> Self {
        Self::new()
    }
}

// Align vertex attributes and both index widths. Never reuse bytes from
// an earlier draw, even when the same buffer is updated twice in one frame.
fn stream_slice(end: usize, bytes: usize, capacity: usize) -> (usize, usize) {
    let aligned = (end + 15) & !15;
    let start = if aligned + bytes > capacity { 0 } else { aligned };
    (start, start + bytes)
}

fn window_action(clear: Option<(f32, f32, f32, f32)>, action: PassAction) -> PassAction {
    match (clear, action) {
        (Some(c), PassAction::Nothing) => PassAction::Clear { color: Some(c), depth: None, stencil: None },
        (Some(c), PassAction::Clear { color: None, depth, stencil }) => PassAction::Clear { color: Some(c), depth, stencil },
        (_, action) => action,
    }
}

fn full_clear(action: &PassAction) -> bool {
    matches!(action, PassAction::Clear { color: Some(_), depth: Some(_), .. })
}

fn continues_pass(old: Option<RenderPass>, new: Option<RenderPass>, action: &PassAction) -> bool {
    old == new && matches!(action, PassAction::Nothing)
}

#[cfg(test)]
mod pass_tests {
    use super::*;

    #[test]
    fn stream_slices_align_without_overwriting_prior_draws() {
        assert_eq!(stream_slice(0, 6, 64), (0, 6));
        assert_eq!(stream_slice(6, 48, 64), (16, 64));
        assert_eq!(stream_slice(63, 2, 64), (0, 2));
    }

    #[test]
    fn window_clear_survives_until_replaced() {
        let c = Some((1., 0., 0., 1.));
        assert!(matches!(window_action(c, PassAction::Nothing), PassAction::Clear { color, .. } if color == c));
        let depth_only = PassAction::Clear { color: None, depth: Some(1.), stencil: None };
        assert!(matches!(window_action(c, depth_only), PassAction::Clear { color, depth: Some(1.), .. } if color == c));
        let next = PassAction::clear_color(0., 0., 1., 1.);
        assert!(matches!(window_action(c, next), PassAction::Clear { color: Some((0., 0., 1., 1.)), .. }));
    }

    #[test]
    fn transient_samples_cannot_load_prior_contents() {
        assert!(full_clear(&PassAction::clear_color(0., 0., 0., 1.)));
        assert!(!full_clear(&PassAction::Nothing));
        assert!(!full_clear(&PassAction::Clear { color: None, depth: Some(1.), stencil: None }));
        assert!(!full_clear(&PassAction::Clear { color: Some((0., 0., 0., 1.)), depth: None, stencil: None }));
    }

    #[test]
    fn only_adjacent_loads_of_the_same_target_can_share_tiles() {
        let atlas = Some(RenderPass(0));
        assert!(continues_pass(None, None, &PassAction::Nothing));
        assert!(continues_pass(atlas, atlas, &PassAction::Nothing));
        assert!(!continues_pass(atlas, None, &PassAction::Nothing));
        assert!(!continues_pass(None, atlas, &PassAction::Nothing));
        assert!(!continues_pass(atlas, Some(RenderPass(1)), &PassAction::Nothing));
        assert!(!continues_pass(None, None, &PassAction::default()));
    }
}

impl MetalContext {
    fn flush_window_clear(&mut self) {
        if self.window_clear.is_some() {
            self.begin_default_pass(PassAction::Nothing);
            self.end_render_pass();
        }
    }

    fn transient_msaa(&self) -> bool {
        self.target.is_some_and(|pass| self.passes[pass.0].samples > 1)
    }

    fn finish_pending(&mut self, discard_depth: bool) {
        if let Some((buffer, blit)) = self.pending_mips.take() {
            unsafe {
                msg_send_![blit, endEncoding];
                msg_send_![buffer, commit];
            }
        }
        if let Some(encoder) = self.pending_encoder.take() {
            // The lens resolves depth on tile. Other targets may resume
            // after a camera change, unless their last user releases depth.
            if !self.transient_msaa() {
                let store = if discard_depth { MTLStoreAction::DontCare } else { MTLStoreAction::Store };
                unsafe { msg_send_![encoder, setDepthStoreAction:store] };
            }
            unsafe { msg_send_![encoder, endEncoding] };
        }
    }

    // Let presentation and work on the next frame overlap. The only shared
    // storage we must protect is the uniform arena we are about to overwrite.
    fn recycle_uniforms(&mut self) {
        let previous = std::mem::replace(&mut self.submitted[self.current_frame_index], nil);
        if !previous.is_null() {
            unsafe {
                const COMPLETED: u64 = 4; // MTLCommandBufferStatusCompleted
                let status: u64 = msg_send![previous, status];
                if status < COMPLETED {
                    msg_send_![previous, waitUntilCompleted];
                }
                msg_send_![previous, release];
            }
        }
    }

    pub fn new() -> MetalContext {
        unsafe {
            let view = crate::window::apple_view();
            assert!(!view.is_null());
            let device: ObjcId = msg_send![view, device];
            assert!(!device.is_null());
            let gpu: ObjcId = msg_send![device, name];
            eprintln!("Native Metal device: {}", apple_util::nsstring_to_string(gpu));
            let command_queue: ObjcId = msg_send![device, newCommandQueue];

            if false {
                let capture_manager = msg_send_![class![MTLCaptureManager], sharedCaptureManager];
                assert!(!capture_manager.is_null());

                let MTLCaptureDestinationGPUTraceDocument = 2u64;
                if !msg_send![
                    capture_manager,
                    supportsDestination: MTLCaptureDestinationGPUTraceDocument
                ] {
                    // put this into Info.plist near the binary (in target/debug/whatever/whatever, not in the working directory)
                    /*
                    <?xml version="1.0" encoding="UTF-8"?>
                    <!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
                    <plist version="1.0">
                    <dict>
                        <key>MetalCaptureEnabled</key>
                        <true/>
                    </dict>
                    </plist>
                    */
                    panic!("capture failed (probably missing Info.plist, read the comment near this panic)");
                }

                let capture_descriptor = msg_send_![msg_send_![class![MTLCaptureDescriptor], alloc], init];
                msg_send_![capture_descriptor, setCaptureObject: device];
                msg_send_![
                    capture_descriptor,
                    setDestination: MTLCaptureDestinationGPUTraceDocument
                ];
                let path = apple_util::str_to_nsstring("/tmp/miniquad.gputrace");
                let url = msg_send_![class!(NSURL), fileURLWithPath: path];
                msg_send_![capture_descriptor, setOutputURL: url];

                let mut error: ObjcId = nil;
                if !msg_send![capture_manager, startCaptureWithDescriptor:capture_descriptor
                              error:&mut error]
                {
                    let description: ObjcId = msg_send![error, localizedDescription];
                    let string = apple_util::nsstring_to_string(description);
                    panic!("Capture error: {}", string);
                }
            }

            MetalContext {
                command_queue,
                command_buffer: None,
                #[cfg(target_os = "ios")]
                counters: (std::env::var("SMR_FRAME_TRACE").as_deref() == Ok("1")
                    && msg_send![view, respondsToSelector:sel!(traceCommands:passes:uploads:)])
                    .then(FrameCounters::default),
                render_encoder: None,
                target: None,
                pending_encoder: None,
                pending_mips: None,
                window_clear: None,
                view,
                device,
                buffers: vec![],
                shaders: vec![],
                pipelines: vec![],
                textures: Textures(Vec::new()),
                passes: vec![],
                index_buffer: None,
                stream: nil,
                stream_end: 0,
                bound_images: [(nil, nil); 16],
                bound_uniforms: nil,
                bound_vertices: [(nil, 0); 2],
                viewport: None,
                scissor: None,
                target_size: (0, 0),
                submitted: [nil; NUM_INFLIGHT_FRAMES],
                current_pipeline: None,
                uniform_buffers: Default::default(),
                current_frame_index: 1,
                current_ub_offset: 0,
            }
        }
    }
}

impl Drop for MetalContext {
    fn drop(&mut self) {
        // All work has been submitted before replacing the host view.
        for i in 0..NUM_INFLIGHT_FRAMES {
            self.current_frame_index = i;
            self.recycle_uniforms();
        }
        for i in 0..self.passes.len() { self.delete_render_pass(RenderPass(i)); }
        for i in 0..self.buffers.len() { self.delete_buffer(BufferId(i)); }
        for i in 0..self.pipelines.len() { self.delete_pipeline(Pipeline(i)); }
        for i in 0..self.shaders.len() { self.delete_shader(ShaderId(i)); }
        for i in 0..self.textures.0.len() { self.delete_texture(TextureId(TextureIdInner::Managed(i))); }
        unsafe {
            for &buffer in self.uniform_buffers.iter().flatten() {
                msg_send_![buffer, release];
            }
            if !self.stream.is_null() { msg_send_![self.stream, release]; }
            msg_send_![self.command_queue, release];
        }
    }
}

impl RenderingBackend for MetalContext {
    fn info(&self) -> ContextInfo {
        ContextInfo {
            backend: Backend::Metal,
            gl_version_string: Default::default(),
            glsl_support: Default::default(),
            features: Features { instancing: true, resolve_attachments: false },
        }
    }
    fn buffer_size(&mut self, buffer: BufferId) -> usize {
        let buffer = &self.buffers[buffer.0];
        buffer.size
    }
    fn delete_buffer(&mut self, buffer: BufferId) {
        let raw = std::mem::replace(&mut self.buffers[buffer.0].raw, nil);
        if !raw.is_null() {
            unsafe {
                msg_send_![raw, release];
            }
        }
    }
    fn delete_texture(&mut self, id: TextureId) {
        let t = self.textures.get_mut(id);
        if t.texture.is_null() {
            return;
        }
        unsafe {
            msg_send_![t.texture, release];
            msg_send_![t.sampler, release];
            msg_send_![t.sampler_descriptor, release];
        }
        t.texture = nil;
    }
    fn apply_viewport(&mut self, x: i32, y: i32, w: i32, h: i32) {
        if self.viewport.replace([x, y, w, h]) == Some([x, y, w, h]) {
            return;
        }
        let r = Viewport { x: x as _, y: (self.target_size.1 - y - h) as _, w: w as _, h: h as _, near: 0., far: 1. };
        unsafe {
            msg_send_![self.render_encoder.unwrap(), setViewport:r];
        }
    }
    fn apply_scissor_rect(&mut self, x: i32, y: i32, w: i32, h: i32) {
        if self.scissor.replace([x, y, w, h]) == Some([x, y, w, h]) {
            return;
        }
        let (width, height) = self.target_size;
        let left = x.clamp(0, width);
        let bottom = y.clamp(0, height);
        let top = y.saturating_add(h).clamp(bottom, height);
        let right = x.saturating_add(w).clamp(left, width);
        let r = MTLScissorRect { x: left as _, y: (height - top) as _, width: (right - left) as _, height: (top - bottom) as _ };
        unsafe {
            msg_send_![self.render_encoder.unwrap(),setScissorRect:r];
        }
    }
    fn texture_set_min_filter(&mut self, texture: TextureId, filter: FilterMode, mipmap_filter: MipmapFilterMode) {
        let texture = self.textures.get_mut(texture);

        let filter = match filter {
            FilterMode::Nearest => MTLSamplerMinMagFilter::Nearest,
            FilterMode::Linear => MTLSamplerMinMagFilter::Linear,
        };

        let mipmap_filter = match mipmap_filter {
            MipmapFilterMode::None => MTLSamplerMipFilter::NotMipmapped,
            MipmapFilterMode::Nearest => MTLSamplerMipFilter::Nearest,
            MipmapFilterMode::Linear => MTLSamplerMipFilter::Linear,
        };

        texture.sampler = unsafe {
            msg_send_![texture.sampler, release];
            let sampler_descriptor = texture.sampler_descriptor;
            msg_send_![sampler_descriptor, setMinFilter: filter];
            msg_send_![sampler_descriptor, setMipFilter: mipmap_filter];
            msg_send_![
                self.device,
                newSamplerStateWithDescriptor: sampler_descriptor
            ]
        };
    }
    fn texture_set_mag_filter(&mut self, texture: TextureId, filter: FilterMode) {
        let texture = self.textures.get_mut(texture);

        let filter = match filter {
            FilterMode::Nearest => MTLSamplerMinMagFilter::Nearest,
            FilterMode::Linear => MTLSamplerMinMagFilter::Linear,
        };

        texture.sampler = unsafe {
            msg_send_![texture.sampler, release];
            msg_send_![texture.sampler_descriptor, setMagFilter: filter];
            msg_send_![self.device, newSamplerStateWithDescriptor: texture.sampler_descriptor]
        };
    }
    fn texture_set_anisotropy(&mut self, id: TextureId, level: u8) {
        let texture = self.textures.get_mut(id);
        unsafe {
            let samples = u64::from(level.clamp(1, 16));
            msg_send_![texture.sampler_descriptor, setMaxAnisotropy:samples];
            let next: ObjcId = msg_send![self.device, newSamplerStateWithDescriptor:texture.sampler_descriptor];
            if !next.is_null() {
                msg_send_![texture.sampler, release];
                texture.sampler = next;
            }
        }
    }
    fn supports_sample_count(&self, samples: i32) -> bool {
        matches!(samples, 1 | 2 | 4 | 8) && unsafe {
            let supported: BOOL = msg_send![self.device, supportsTextureSampleCount:samples as u64];
            supported == YES
        }
    }
    fn multisample_pass(&mut self, pass: RenderPass, samples: i32) -> bool {
        if samples <= 1 || !self.supports_sample_count(samples) {
            return false;
        }
        let p = &self.passes[pass.0];
        if p.samples != 1 || p.texture.len() != 1 {
            return false;
        }
        // Keep the public attachments single-sampled for the lens. Install
        // both transient attachments together or keep the original pass intact.
        unsafe {
            let allocate = |source: TextureId| -> ObjcId {
                let texture = self.textures.get(source);
                let format: MTLPixelFormat = msg_send![texture.texture, pixelFormat];
                let desc = msg_send_![class!(MTLTextureDescriptor),
                    texture2DDescriptorWithPixelFormat:format width:texture.params.width as u64
                    height:texture.params.height as u64 mipmapped:NO];
                msg_send_![desc, setTextureType:MTLTextureType::D2Multisample];
                msg_send_![desc, setSampleCount:samples as u64];
                // Apple GPUs can keep every sample in tile memory. Other
                // GPUs still benefit from skipping the multisample store.
                let storage = if cfg!(all(target_arch = "aarch64", not(target_abi = "sim"))) {
                    MTLStorageMode::Memoryless
                } else {
                    MTLStorageMode::Private
                };
                msg_send_![desc, setStorageMode:storage];
                msg_send_![desc, setUsage:MTLTextureUsage::RenderTarget];
                msg_send_![self.device, newTextureWithDescriptor:desc]
            };
            let color = allocate(p.texture[0]);
            let depth = allocate(p.depth);
            if color.is_null() || depth.is_null() {
                for tex in [color, depth] {
                    if !tex.is_null() { msg_send_![tex, release]; }
                }
                return false;
            }
            let colors = msg_send_![p.render_pass_desc, colorAttachments];
            let c = msg_send_![colors, objectAtIndexedSubscript:0u64];
            let d = msg_send_![p.render_pass_desc, depthAttachment];
            for (attachment, texture) in [(c, color), (d, depth)] {
                let resolve = msg_send_![attachment, texture];
                msg_send_![attachment, setResolveTexture:resolve];
                msg_send_![attachment, setTexture:texture];
                msg_send_![texture, release];
            }
            self.passes[pass.0].samples = samples as u64;
            true
        }
    }
    fn texture_set_wrap(&mut self, texture: TextureId, wrap_x: TextureWrap, wrap_y: TextureWrap) {
        let texture = self.textures.get_mut(texture);

        let wrap_s = match wrap_x {
            TextureWrap::Repeat => MTLSamplerAddressMode::Repeat,
            TextureWrap::Mirror => MTLSamplerAddressMode::MirrorRepeat,
            TextureWrap::Clamp => MTLSamplerAddressMode::ClampToEdge,
        };

        let wrap_t = match wrap_y {
            TextureWrap::Repeat => MTLSamplerAddressMode::Repeat,
            TextureWrap::Mirror => MTLSamplerAddressMode::MirrorRepeat,
            TextureWrap::Clamp => MTLSamplerAddressMode::ClampToEdge,
        };

        texture.sampler = unsafe {
            msg_send_![texture.sampler, release];
            //msg_send_![texture.sampler_descriptor, setRAddressMode: wrap];
            msg_send_![texture.sampler_descriptor, setSAddressMode: wrap_s];
            msg_send_![texture.sampler_descriptor, setTAddressMode: wrap_t];
            msg_send_![self.device, newSamplerStateWithDescriptor: texture.sampler_descriptor]
        };
    }
    fn texture_resize(&mut self, _texture: TextureId, _width: u32, _height: u32, _bytes: Option<&[u8]>) {
        unimplemented!()
    }
    fn texture_read_pixels(&mut self, _texture: TextureId, _bytes: &mut [u8]) {
        unimplemented!()
    }
    fn texture_generate_mipmaps(&mut self, texture: TextureId) {
        // A 1x1 fallback has no lower level for a blit encoder to fill.
        let levels: u64 = unsafe { msg_send![self.textures.get(texture).texture, mipmapLevelCount] };
        if levels < 2 {
            return;
        }
        unsafe {
            let image = self.textures.get(texture).texture;
            if (self.pending_encoder.is_some() || self.render_encoder.is_some()) && self.transient_msaa() {
                // A new CPU-uploaded texture can arrive mid-draw. Batch
                // its mips ahead of the frame on the same queue, without
                // interrupting the encoder that owns the MSAA samples.
                let queue = self.command_queue;
                let (_, blit) = *self.pending_mips.get_or_insert_with(|| {
                    let buffer: ObjcId = msg_send![queue, commandBuffer];
                    (buffer, msg_send_![buffer, blitCommandEncoder])
                });
                msg_send_![blit, generateMipmapsForTexture:image];
                #[cfg(target_os = "ios")]
                msg_send_![blit, optimizeContentsForGPUAccess:image];
                return;
            }
            self.finish_pending(false);
            if self.command_buffer.is_none() {
                self.command_buffer = Some(msg_send![self.command_queue, commandBuffer]);
            }
            let command_buffer = self.command_buffer.unwrap();
            let encoder = msg_send_![command_buffer, blitCommandEncoder];
            msg_send_![encoder, generateMipmapsForTexture:image];
            // These static images are read many times after their CPU upload.
            #[cfg(target_os = "ios")]
            msg_send_![encoder, optimizeContentsForGPUAccess:image];
            msg_send_![encoder, endEncoding];
        }
    }
    fn texture_params(&self, texture: TextureId) -> TextureParams {
        let texture = self.textures.get(texture);
        texture.params
    }
    unsafe fn texture_raw_id(&self, texture: TextureId) -> RawId {
        let texture = self.textures.get(texture);
        RawId::Metal(texture.texture)
    }

    fn clear(&mut self, color: Option<(f32, f32, f32, f32)>, depth: Option<f32>, stencil: Option<i32>) {
        if color.is_some() && depth.is_none() && stencil.is_none() {
            self.window_clear = color;
            return;
        }
        self.begin_default_pass(PassAction::Clear { color, depth, stencil });
        self.end_render_pass();
    }

    fn new_render_pass_mrt(
        &mut self,
        color_img: &[TextureId],
        resolve_img: Option<&[TextureId]>,
        depth_img: Option<TextureId>,
    ) -> RenderPass {
        if resolve_img.is_some() {
            unimplemented!("resolve textures are not yet implemented on metal");
        }
        unsafe {
            let render_pass_desc = msg_send_![class!(MTLRenderPassDescriptor), renderPassDescriptor];
            msg_send_![render_pass_desc, retain];
            assert!(!render_pass_desc.is_null());
            for (i, color_img) in color_img.iter().enumerate() {
                let color_texture = self.textures.get(*color_img).texture;
                let color_attachment = msg_send_![msg_send_![render_pass_desc, colorAttachments], objectAtIndexedSubscript:i];
                msg_send_![color_attachment, setTexture: color_texture];
                msg_send_![color_attachment, setLoadAction: MTLLoadAction::Clear];
                msg_send_![color_attachment, setStoreAction: MTLStoreAction::Store];
            }
            // Every pipeline declares a depth attachment. The pass descriptor
            // retains a private depth texture for color-only targets.
            let owns_depth = depth_img.is_none();
            let depth_img = depth_img.unwrap_or_else(|| {
                let color = self.texture_params(color_img[0]);
                self.new_render_texture(TextureParams {
                    width: color.width,
                    height: color.height,
                    format: TextureFormat::Depth,
                    ..Default::default()
                })
            });
            {
                let depth_texture = self.textures.get(depth_img).texture;

                let depth_attachment = msg_send_![render_pass_desc, depthAttachment];
                msg_send_![depth_attachment, setTexture: depth_texture];
                msg_send_![depth_attachment, setLoadAction: MTLLoadAction::Clear];
                msg_send_![depth_attachment, setStoreAction: MTLStoreAction::Store];
                msg_send_![depth_attachment, setClearDepth:1.];
            }
            let pass = RenderPassInternal { render_pass_desc, texture: color_img.to_vec(), depth: depth_img, owns_depth, samples: 1 };

            self.passes.push(pass);

            RenderPass(self.passes.len() - 1)
        }
    }

    fn delete_render_pass(&mut self, render_pass: RenderPass) {
        if self.target == Some(render_pass) {
            self.finish_pending(false);
        }
        let render_pass = &mut self.passes[render_pass.0];
        let descriptor = std::mem::replace(&mut render_pass.render_pass_desc, nil);
        if descriptor.is_null() { return; }
        unsafe {
            msg_send_![descriptor, release];
            if render_pass.owns_depth {
                let depth = render_pass.depth;
                self.delete_texture(depth);
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn supports_render_rays(&self) -> bool {
        unsafe {
            let available: BOOL = msg_send![self.device, respondsToSelector:sel!(supportsRaytracingFromRender)];
            if available != YES { return false; }
            let supported: BOOL = msg_send![self.device, supportsRaytracingFromRender];
            supported == YES
        }
    }

    #[cfg(target_os = "macos")]
    fn triangle_scene(&mut self, meshes: &[(BufferId, BufferId)]) -> Option<TriangleScene> {
        #[repr(C)]
        struct Sizes {
            structure: usize,
            scratch: usize,
            refit: usize,
        }
        assert!(self.render_encoder.is_none());
        if meshes.is_empty() || !self.supports_render_rays() { return None; }
        unsafe {
            let all = msg_send_![class!(NSMutableArray), array];
            for &(vertices, indices) in meshes {
                let v = &self.buffers[vertices.0];
                let i = &self.buffers[indices.0];
                if v.raw.is_null() || i.raw.is_null() || v.stream || i.stream || v.element_size < 12 {
                    return None;
                }
                let kind = match i.element_size {
                    2 => MTLIndexType::UInt16,
                    4 => MTLIndexType::UInt32,
                    _ => return None,
                };
                let count = i.size / (3 * i.element_size);
                if count == 0 { return None; }
                let g = msg_send_![class!(MTLAccelerationStructureTriangleGeometryDescriptor), descriptor];
                let () = msg_send![g, setVertexBuffer:v.raw];
                let () = msg_send![g, setVertexStride:v.element_size];
                let () = msg_send![g, setIndexBuffer:i.raw];
                let () = msg_send![g, setIndexType:kind];
                let () = msg_send![g, setTriangleCount:count];
                let () = msg_send![g, setOpaque:YES];
                let () = msg_send![all, addObject:g];
            }
            let desc = msg_send_![class!(MTLPrimitiveAccelerationStructureDescriptor), descriptor];
            let () = msg_send![desc, setGeometryDescriptors:all];
            let sizes: Sizes = msg_send![self.device, accelerationStructureSizesWithDescriptor:desc];
            let scene = msg_send_![self.device, newAccelerationStructureWithSize:sizes.structure];
            if scene.is_null() { return None; }
            let mut scene = TriangleScene { raw: scene, build: nil };
            let scratch = msg_send_![self.device, newBufferWithLength:sizes.scratch.max(1) options:MTLResourceOptions::StorageModePrivate];
            if scratch.is_null() { return None; }

            // These immutable buffers were filled by the CPU. No dependency
            // on this frame's render queue. Commands retain their inputs.
            let queue = msg_send_![self.device, newCommandQueue];
            if queue.is_null() {
                let () = msg_send![scratch, release];
                return None;
            }
            let commands = msg_send_![queue, commandBuffer];
            let () = msg_send![queue, release];
            let encoder = msg_send_![commands, accelerationStructureCommandEncoder];
            if encoder.is_null() {
                let () = msg_send![scratch, release];
                return None;
            }
            let () = msg_send![encoder, buildAccelerationStructure:scene.raw
                descriptor:desc scratchBuffer:scratch scratchBufferOffset:0usize];
            let () = msg_send![encoder, endEncoding];
            let () = msg_send![scratch, release];
            scene.build = msg_send_![commands, retain];
            let () = msg_send![commands, commit];
            Some(scene)
        }
    }

    #[cfg(target_os = "macos")]
    fn bind_triangle_scene(&mut self, scene: &TriangleScene) {
        assert!(scene.build.is_null(), "unfinished triangle scene");
        let encoder = self.render_encoder.expect("triangle scene outside render pass");
        unsafe {
            let () = msg_send![encoder, setFragmentAccelerationStructure:scene.raw atBufferIndex:1usize];
        }
    }

    fn discard_render_pass_depth(&mut self, pass: RenderPass) {
        if self.target == Some(pass) {
            self.finish_pending(true);
        }
    }

    fn render_pass_depth_attachment(&self, pass: RenderPass) -> Option<TextureId> {
        Some(self.passes[pass.0].depth)
    }

    fn render_pass_color_attachments(&self, render_pass: RenderPass) -> &[TextureId] {
        &self.passes[render_pass.0].texture
    }

    fn new_buffer(&mut self, _: BufferType, usage: BufferUsage, data: BufferSource) -> BufferId {
        let (size, element_size) = match &data {
            BufferSource::Slice(d) => (d.size, d.element_size),
            BufferSource::Empty { size, element_size } => (*size, *element_size),
        };
        let id = BufferId(self.buffers.len());
        self.buffers.push(Buffer { raw: nil, stream: usage == BufferUsage::Stream, offset: 0, size, element_size });
        if let BufferSource::Slice(_) = data {
            self.buffer_update(id, data);
        }
        id
    }

    fn buffer_update(&mut self, id: BufferId, data: BufferSource) {
        let BufferSource::Slice(d) = data else { panic!("buffer update needs bytes") };
        let b = &mut self.buffers[id.0];
        assert!(d.size <= b.size);
        if d.size == 0 {
            return;
        }
        unsafe {
            const PAGE: usize = 256 * 1024;
            let raw: ObjcId = if b.stream && d.size <= PAGE / 2 {
                let (offset, end) = stream_slice(self.stream_end, d.size, PAGE);
                if offset == 0 {
                    if !self.stream.is_null() {
                        msg_send_![self.stream, release];
                    }
                    self.stream = msg_send![self.device, newBufferWithLength:PAGE options:MTLResourceOptions::StorageModeShared];
                    assert!(!self.stream.is_null());
                }
                let dest: *mut u8 = msg_send![self.stream, contents];
                std::ptr::copy_nonoverlapping(d.ptr.cast::<u8>(), dest.add(offset), d.size);
                self.stream_end = end;
                b.offset = offset;
                msg_send![self.stream, retain]
            } else {
                b.offset = 0;
                msg_send![self.device,newBufferWithBytes:d.ptr length:d.size options:MTLResourceOptions::StorageModeShared]
            };
            assert!(!raw.is_null());
            if !b.raw.is_null() {
                msg_send_![b.raw, release];
            }
            b.raw = raw;
        }
    }

    fn new_shader(&mut self, shader: ShaderSource, _meta: ShaderMeta) -> Result<ShaderId, ShaderError> {
        unsafe {
            let program = match shader {
                ShaderSource::Msl { program } => program,
                _ => panic!("OpenGl source on Metal context"),
            };
            let shader = apple_util::str_to_nsstring(program);
            let mut error: ObjcId = nil;
            let library: ObjcId = msg_send![
                self.device,
                newLibraryWithSource: shader
                options:nil
                error: &mut error
            ];
            if library.is_null() {
                let description: ObjcId = msg_send![error, localizedDescription];
                let string = apple_util::nsstring_to_string(description);
                return Err(ShaderError::LinkError(string));
            }

            let vertex_function: ObjcId = msg_send![library, newFunctionWithName: apple_util::str_to_nsstring("vertexShader")];
            assert!(!vertex_function.is_null());
            let fragment_function: ObjcId = msg_send![library, newFunctionWithName: apple_util::str_to_nsstring("fragmentShader")];
            assert!(!fragment_function.is_null());
            msg_send_![library, release];
            let shader = ShaderInternal { vertex_function, fragment_function };
            self.shaders.push(shader);
            Ok(ShaderId(self.shaders.len() - 1))
        }
    }

    fn new_texture(&mut self, access: TextureAccess, bytes: TextureSource, params: TextureParams) -> TextureId {
        let descriptor = unsafe {
            msg_send_![class!(MTLTextureDescriptor),
                       texture2DDescriptorWithPixelFormat:MTLPixelFormat::from(params.format)
                       width: params.width as u64
                       height: params.height as u64
                       mipmapped: (params.allocate_mipmaps || access == TextureAccess::Static) as BOOL]
        };

        unsafe {
            msg_send_![descriptor, setCpuCacheMode: MTLCPUCacheMode::DefaultCache];

            if access == TextureAccess::RenderTarget {
                if params.format != TextureFormat::Depth {
                    let pixel_format: MTLPixelFormat = msg_send![self.view, colorPixelFormat];
                    msg_send_![descriptor, setPixelFormat: pixel_format];
                }
                msg_send_![descriptor, setStorageMode: MTLStorageMode::Private];
                msg_send_![
                    descriptor,
                    setUsage: MTLTextureUsage::RenderTarget as u64
                        | MTLTextureUsage::ShaderRead as u64

                ];
            } else {
                msg_send_![descriptor, setUsage: MTLTextureUsage::ShaderRead];
                #[cfg(target_os = "macos")]
                {
                    msg_send_![descriptor, setStorageMode: MTLStorageMode::Managed];
                    msg_send_![
                        descriptor,
                        setResourceOptions: MTLResourceOptions::StorageModeManaged
                    ];
                }
                #[cfg(target_os = "ios")]
                {
                    msg_send_![descriptor, setStorageMode: MTLStorageMode::Shared];
                    msg_send_![
                        descriptor,
                        setResourceOptions: MTLResourceOptions::StorageModeShared
                    ];
                }
            }
        };

        match params.kind {
            TextureKind::Texture2D => {
                // on metal textureType2D is the default, nothing to do here
            }
            TextureKind::CubeMap => unsafe {
                msg_send_![descriptor, setTextureType: MTLTextureType::CubeArray];
            },
        }

        let texture = unsafe {
            let sampler_descriptor = msg_send_![class!(MTLSamplerDescriptor), new];

            let min_filter = match params.min_filter {
                FilterMode::Nearest => MTLSamplerMinMagFilter::Nearest,
                FilterMode::Linear => MTLSamplerMinMagFilter::Linear,
            };

            let mag_filter = match params.mag_filter {
                FilterMode::Nearest => MTLSamplerMinMagFilter::Nearest,
                FilterMode::Linear => MTLSamplerMinMagFilter::Linear,
            };

            let mipmap_filter = match params.mipmap_filter {
                MipmapFilterMode::None => MTLSamplerMipFilter::NotMipmapped,
                MipmapFilterMode::Nearest => MTLSamplerMipFilter::Nearest,
                MipmapFilterMode::Linear => MTLSamplerMipFilter::Linear,
            };
            msg_send_![sampler_descriptor, setMinFilter: min_filter];
            msg_send_![sampler_descriptor, setMagFilter: mag_filter];
            msg_send_![sampler_descriptor, setMipFilter: mipmap_filter];

            let sampler_state = msg_send_![
                self.device,
                newSamplerStateWithDescriptor: sampler_descriptor
            ];
            let raw_texture = msg_send_![self.device, newTextureWithDescriptor: descriptor];
            assert!(!raw_texture.is_null());
            self.textures.0.push(Texture { sampler: sampler_state, texture: raw_texture, sampler_descriptor, params });
            TextureId(TextureIdInner::Managed(self.textures.0.len() - 1))
        };

        match bytes {
            TextureSource::Empty => {}
            TextureSource::Bytes(bytes) => {
                assert_eq!(params.format.size(params.width, params.height) as usize, bytes.len());

                self.texture_update_part(texture, 0, 0, params.width as _, params.height as _, bytes);
            }
            TextureSource::Array(array) => {
                for (n, face) in array.iter().enumerate() {
                    for (mipmap_level, bytes) in face.iter().enumerate() {
                        let raw_texture = self.textures.get(texture).texture;
                        let region = MTLRegion {
                            origin: MTLOrigin { x: 0_u64, y: 0_u64, z: 0 },
                            size: MTLSize { width: params.width as u64, height: params.height as u64, depth: 1 },
                        };
                        assert!(bytes.len() as u32 == params.width * params.height * 4);
                        unsafe {
                            msg_send_![raw_texture, replaceRegion:region
                                  mipmapLevel:mipmap_level
                                  slice: n
                                  withBytes:bytes.as_ptr()
                                  bytesPerRow:(params.width * 4) as u64
                                  bytesPerImage:0
                            ];
                        }
                    }
                }
            }
        }
        texture
    }

    fn texture_update_part(&mut self, texture: TextureId, x_offset: i32, y_offset: i32, width: i32, height: i32, bytes: &[u8]) {
        #[cfg(target_os = "ios")]
        if let Some(stats) = &mut self.counters {
            stats.upload_bytes += bytes.len() as u64;
        }
        let raw_texture = self.textures.get(texture).texture;
        let region = MTLRegion {
            origin: MTLOrigin { x: x_offset as u64, y: y_offset as u64, z: 0 },
            size: MTLSize { width: width as u64, height: height as u64, depth: 1 },
        };
        unsafe {
            msg_send_![raw_texture, replaceRegion:region
                       mipmapLevel:0
                       withBytes:bytes.as_ptr()
                       bytesPerRow:(width * 4) as u64];
        }
    }

    fn new_pipeline(
        &mut self,
        buffer_layout: &[BufferLayout],
        attributes: &[VertexAttribute],
        shader: ShaderId,
        params: PipelineParams,
    ) -> Pipeline {
        unsafe {
            let shader_internal = &self.shaders[shader.0];

            let vertex_descriptor: ObjcId = msg_send![class!(MTLVertexDescriptor), vertexDescriptor];

            let attribute = |i, buffer_index, offset, format: MTLVertexFormat| {
                let mtl_attribute_desc = msg_send_![
                    msg_send_![vertex_descriptor, attributes],
                    objectAtIndexedSubscript: i
                ];
                msg_send_![mtl_attribute_desc, setBufferIndex: buffer_index];
                msg_send_![mtl_attribute_desc, setOffset: offset];
                msg_send_![mtl_attribute_desc, setFormat: format];
            };
            let layout = |i, step_func: VertexStep, stride, step_rate| {
                let mtl_buffer_desc = msg_send_![
                    msg_send_![vertex_descriptor, layouts],
                    objectAtIndexedSubscript: i
                ];
                let step_func: MTLVertexStepFunction = step_func.into();
                msg_send_![mtl_buffer_desc, setStride: stride];
                msg_send_![mtl_buffer_desc, setStepFunction: step_func];
                msg_send_![mtl_buffer_desc, setStepRate: step_rate];
            };

            let mut offsets = [0u64; 50];
            for (i, a) in attributes.iter().enumerate() {
                let offset = &mut offsets[a.buffer_index];
                attribute(i as u64, a.buffer_index as u64 + 1, *offset, a.format.into());
                *offset += a.format.size_bytes() as u64;
            }
            for (i, buffer) in buffer_layout.iter().enumerate() {
                layout(
                    i as u64 + 1,
                    buffer.step_func,
                    if buffer.stride == 0 { offsets[i] } else { buffer.stride as u64 },
                    buffer.step_rate as u64,
                );
            }

            let descriptor = msg_send_![class!(MTLRenderPipelineDescriptor), new];
            msg_send_![descriptor, setVertexFunction:shader_internal.vertex_function];
            msg_send_![descriptor, setFragmentFunction:shader_internal.fragment_function];
            msg_send_![descriptor, setVertexDescriptor: vertex_descriptor];
            let color_attachments = msg_send_![descriptor, colorAttachments];
            for i in 0..1 {
                let color_attachment = msg_send_![color_attachments, objectAtIndexedSubscript: i];
                let view_pixel_format: MTLPixelFormat = msg_send![self.view, colorPixelFormat];
                msg_send_![color_attachment, setPixelFormat: view_pixel_format];
                if params.color_write == (false, false, false, false) {
                    msg_send_![color_attachment,setWriteMask:0u64];
                }
                if let Some(color_blend) = params.color_blend {
                    msg_send_![color_attachment, setBlendingEnabled: true];

                    let BlendState { equation: eq_rgb, sfactor: src_rgb, dfactor: dst_rgb } = color_blend;
                    let BlendState { equation: eq_alpha, sfactor: src_alpha, dfactor: dst_alpha } =
                        params.alpha_blend.unwrap_or(color_blend);
                    msg_send_![
                        color_attachment,
                        setRgbBlendOperation: MTLBlendOperation::from(eq_rgb)
                    ];
                    msg_send_![
                        color_attachment,
                        setAlphaBlendOperation: MTLBlendOperation::from(eq_alpha)
                    ];
                    msg_send_![
                        color_attachment,
                        setSourceRGBBlendFactor: MTLBlendFactor::from(src_rgb)
                    ];
                    msg_send_![
                        color_attachment,
                        setSourceRGBBlendFactor: MTLBlendFactor::from(src_rgb)
                    ];
                    msg_send_![
                        color_attachment,
                        setSourceAlphaBlendFactor: MTLBlendFactor::from(src_alpha)
                    ];
                    msg_send_![
                        color_attachment,
                        setDestinationRGBBlendFactor: MTLBlendFactor::from(dst_rgb)
                    ];
                    msg_send_![
                        color_attachment,
                        setDestinationAlphaBlendFactor: MTLBlendFactor::from(dst_alpha)
                    ];
                }
            }
            msg_send_![
                descriptor,
                setDepthAttachmentPixelFormat: MTLPixelFormat::Depth32Float
            ];

            let mut error: ObjcId = nil;
            let pipeline_state: ObjcId = msg_send![
                self.device,
                newRenderPipelineStateWithDescriptor: descriptor
                error: &mut error
            ];
            if pipeline_state.is_null() {
                let description: ObjcId = msg_send![error, localizedDescription];
                let string = apple_util::nsstring_to_string(description);
                panic!("newRenderPipelineStateWithDescriptor error: {}", string);
            }

            let depth_stencil_desc = msg_send_![class!(MTLDepthStencilDescriptor), new];
            msg_send_![depth_stencil_desc, setDepthWriteEnabled: BOOL::from(params.depth_write)];
            msg_send_![depth_stencil_desc, setDepthCompareFunction: MTLCompareFunction::from(params.depth_test)];

            // if let Some(stencil_test) = params.stencil_test {
            //     let back_face_stencil_desc = StencilDescriptor::new();
            //     back_face_stencil_desc.set_stencil_compare_function(stencil_test.back.test_func.into());
            //     back_face_stencil_desc.set_stencil_failure_operation(stencil_test.back.fail_op.into());
            //     back_face_stencil_desc
            //         .set_depth_failure_operation(stencil_test.back.depth_fail_op.into());
            //     back_face_stencil_desc.set_read_mask(stencil_test.back.test_mask);
            //     back_face_stencil_desc.set_write_mask(stencil_test.back.write_mask);

            //     depth_stencil_desc.set_back_face_stencil(Some(back_face_stencil_desc.as_ref()));

            //     let front_face_stencil_desc = StencilDescriptor::new();
            //     front_face_stencil_desc
            //         .set_stencil_compare_function(stencil_test.front.test_func.into());
            //     front_face_stencil_desc
            //         .set_stencil_failure_operation(stencil_test.front.fail_op.into());
            //     front_face_stencil_desc
            //         .set_depth_failure_operation(stencil_test.front.depth_fail_op.into());
            //     front_face_stencil_desc.set_read_mask(stencil_test.front.test_mask);
            //     front_face_stencil_desc.set_write_mask(stencil_test.front.write_mask);

            //     depth_stencil_desc.set_front_face_stencil(Some(front_face_stencil_desc.as_ref()))
            // }

            let depth_stencil_state = msg_send_![
                self.device,
                newDepthStencilStateWithDescriptor: depth_stencil_desc
            ];

            msg_send_![depth_stencil_desc, release];
            let pipeline = PipelineInternal {
                descriptor,
                states: [pipeline_state, nil, nil, nil],
                depth_stencil_state,
                //layout: buffer_layout.to_vec(),
                //attributes: vertex_layout,
                _shader: shader,
                cull: match params.cull_face {
                    CullFace::Nothing => 0,
                    CullFace::Front => 1,
                    CullFace::Back => 2,
                },
                winding: match params.front_face_order {
                    FrontFaceOrder::Clockwise => 0,
                    FrontFaceOrder::CounterClockwise => 1,
                },
            };

            self.pipelines.push(pipeline);

            Pipeline(self.pipelines.len() - 1)
        }
    }

    fn apply_pipeline(&mut self, pipeline: &Pipeline) {
        assert!(self.render_encoder.is_some(), "apply_pipeline before begin_pass");
        let render_encoder = self.render_encoder.unwrap();

        if self.current_pipeline == Some(*pipeline) {
            return;
        }
        unsafe {
            self.current_pipeline = Some(*pipeline);
            let samples = self.target.map_or(1, |p| self.passes[p.0].samples);
            let pipeline = &mut self.pipelines[pipeline.0];
            let state = &mut pipeline.states[samples.trailing_zeros() as usize];
            if state.is_null() {
                let mut error: ObjcId = nil;
                msg_send_![pipeline.descriptor, setRasterSampleCount:samples];
                *state = msg_send![self.device, newRenderPipelineStateWithDescriptor:pipeline.descriptor error:&mut error];
                assert!(!state.is_null(), "Failed to create {}x MSAA pipeline", samples);
            }
            let state = *state;
            msg_send_![render_encoder, setRenderPipelineState:state];
            msg_send_![render_encoder, setDepthStencilState:pipeline.depth_stencil_state];
            msg_send_![render_encoder, setFrontFacingWinding:pipeline.winding];
            msg_send_![render_encoder, setCullMode:pipeline.cull];
        }
    }

    fn apply_bindings_from_slice(&mut self, vertex_buffers: &[BufferId], index_buffer: BufferId, textures: &[TextureId]) {
        assert!(self.render_encoder.is_some(), "apply_bindings before begin_pass");

        unsafe {
            let render_encoder = self.render_encoder.unwrap();
            for (index, vertex_buffer) in vertex_buffers.iter().enumerate() {
                let buffer = &self.buffers[vertex_buffer.0];
                if let Some(slot) = self.bound_vertices.get_mut(index) {
                    let binding = (buffer.raw, buffer.offset);
                    if *slot == binding {
                        continue;
                    }
                    *slot = binding;
                }
                let () = msg_send![render_encoder,
                                   setVertexBuffer:buffer.raw
                                   offset:buffer.offset
                                   atIndex:(index + 1) as u64];
            }
            let index_buffer = &mut self.buffers[index_buffer.0];
            self.index_buffer = Some((index_buffer.raw, index_buffer.element_size, index_buffer.offset));

            for (n, img) in textures.iter().enumerate() {
                let Texture { sampler, texture, .. } = self.textures.get(*img);
                let old = self.bound_images.get(n).copied().unwrap_or((nil, nil));
                if sampler != old.0 {
                    msg_send_![render_encoder, setFragmentSamplerState:sampler atIndex:n];
                }
                if texture != old.1 {
                    msg_send_![render_encoder, setFragmentTexture:texture atIndex:n];
                }
                if let Some(slot) = self.bound_images.get_mut(n) {
                    *slot = (sampler, texture);
                }
            }
        }
    }

    fn apply_uniforms_from_bytes(&mut self, uniform_ptr: *const u8, size: usize) {
        assert!(self.current_pipeline.is_some(), "apply_uniforms before apply_pipeline");
        assert!(self.render_encoder.is_some(), "apply_uniforms before begin_pass");

        let render_encoder = self.render_encoder.unwrap();

        // A single oversized binding cannot use a standard page.
        if size as u64 > MAX_UNIFORM_BUFFER_SIZE {
            unsafe {
                let spill: ObjcId =
                    msg_send![self.device,newBufferWithBytes:uniform_ptr length:size options:MTLResourceOptions::StorageModeShared];
                assert!(!spill.is_null());
                msg_send_![render_encoder,setVertexBuffer:spill offset:0u64 atIndex:0u64];
                msg_send_![render_encoder,setFragmentBuffer:spill offset:0u64 atIndex:0u64];
                self.bound_uniforms = nil;
                msg_send_![spill, release];
            }
            return;
        }

        if self.current_ub_offset == 0 {
            self.recycle_uniforms();
        }
        let (page, offset, next) = uniform_slice(self.current_ub_offset, size as u64);
        let pages = &mut self.uniform_buffers[self.current_frame_index];
        unsafe {
            if page == pages.len() {
                // Shared storage on Apple silicon needs no per-draw didModifyRange.
                let options = MTLResourceOptions::CPUCacheModeWriteCombined;
                #[cfg(all(target_os = "macos", not(target_arch = "aarch64")))]
                let options = options | MTLResourceOptions::StorageModeManaged;
                let buffer: ObjcId = msg_send![self.device, newBufferWithLength:MAX_UNIFORM_BUFFER_SIZE options:options];
                assert!(!buffer.is_null());
                pages.push(buffer);
            }
            let buffer = pages[page];
            let dest: *mut std::ffi::c_void = msg_send![buffer, contents];
            std::ptr::copy(uniform_ptr as _, dest.add(offset as usize), size);

            #[cfg(all(target_os = "macos", not(target_arch = "aarch64")))]
            msg_send_![buffer, didModifyRange:NSRange::new(offset, size as u64)];

            if self.bound_uniforms == buffer {
                msg_send_![render_encoder, setVertexBufferOffset:offset atIndex:0u64];
                msg_send_![render_encoder, setFragmentBufferOffset:offset atIndex:0u64];
            } else {
                msg_send_![render_encoder, setVertexBuffer:buffer offset:offset atIndex:0u64];
                msg_send_![render_encoder, setFragmentBuffer:buffer offset:offset atIndex:0u64];
                self.bound_uniforms = buffer;
            }
        }
        self.current_ub_offset = next;
    }

    fn begin_default_pass(&mut self, action: PassAction) {
        self.begin_pass(None, action)
    }

    fn begin_pass(&mut self, pass: Option<RenderPass>, action: PassAction) {
        assert!(self.render_encoder.is_none(), "nested Metal render passes");
        let action = if pass.is_none() {
            window_action(self.window_clear.take(), action)
        } else {
            action
        };
        if self.pending_encoder.is_some() && continues_pass(self.target, pass, &action) {
            self.render_encoder = self.pending_encoder.take();
            // A shadow tile or clipped UI batch may have changed either rect.
            let (w, h) = self.target_size;
            self.apply_viewport(0, 0, w, h);
            self.apply_scissor_rect(0, 0, w, h);
            return;
        }
        self.finish_pending(false);
        self.target = pass;
        unsafe {
            if self.command_buffer.is_none() {
                self.command_buffer = Some(msg_send![self.command_queue, commandBuffer]);
            }

            let (descriptor, width, height) = match pass {
                None => {
                    let (screen_width, screen_height) = crate::window::screen_size();
                    (msg_send_![self.view, currentRenderPassDescriptor], screen_width as f64, screen_height as f64)
                }
                Some(pass) => {
                    let pass = &self.passes[pass.0];
                    // new_render_pass will panic with both color and depth components none
                    // so unwrap is safe here
                    let texture = pass
                        .texture
                        .first()
                        .copied()
                        //.or(pass.depth_texture)
                        .unwrap();

                    (pass.render_pass_desc, self.textures.get(texture).params.width as f64, self.textures.get(texture).params.height as f64)
                }
            };
            assert!(!descriptor.is_null());
            self.target_size = (width as i32, height as i32);
            let depth = msg_send_![descriptor, depthAttachment];
            let z = match action {
                PassAction::Clear { depth, .. } => depth,
                _ => None,
            };
            if let Some(z) = z {
                msg_send_![depth,setLoadAction:MTLLoadAction::Clear];
                msg_send_![depth,setClearDepth:z as f64];
            } else {
                msg_send_![depth,setLoadAction:MTLLoadAction::Load];
            }
            let transient = self.transient_msaa();
            assert!(!transient || full_clear(&action), "transient Metal MSAA requires a fresh color and depth clear");
            let depth_store = if transient { MTLStoreAction::MultisampleResolve } else { MTLStoreAction::Unknown };
            msg_send_![depth,setStoreAction:depth_store];

            let color_attachments = msg_send_![descriptor, colorAttachments];
            let color_attachment = msg_send_![color_attachments, objectAtIndexedSubscript: 0];

            let store = if transient {
                MTLStoreAction::MultisampleResolve
            } else {
                MTLStoreAction::Store
            };
            msg_send_![color_attachment, setStoreAction:store];

            match action {
                PassAction::Clear { color, .. } => {
                    msg_send_![color_attachment, setLoadAction: MTLLoadAction::Clear];

                    if let Some(color) = color {
                        msg_send_![color_attachment, setClearColor:MTLClearColor::new(color.0 as _, color.1 as _, color.2 as _, color.3 as _)];
                    }
                }
                PassAction::Nothing => {
                    msg_send_![color_attachment, setLoadAction: MTLLoadAction::Load];
                }
            }

            #[cfg(target_os = "ios")]
            if let Some(stats) = &mut self.counters {
                stats.passes += 1;
            }
            let render_encoder = msg_send_![
                self.command_buffer.unwrap(),
                renderCommandEncoderWithDescriptor: descriptor
            ];

            self.bound_images.fill((nil, nil));
            self.bound_uniforms = nil;
            self.bound_vertices.fill((nil, 0));
            self.viewport = None;
            self.scissor = None;
            self.current_pipeline = None;
            self.render_encoder = Some(render_encoder);
        }
    }

    fn end_render_pass(&mut self) {
        assert!(self.render_encoder.is_some(), "end_render_pass unpaired with begin_render_pass!");

        self.pending_encoder = self.render_encoder.take();
        self.index_buffer = None;
    }

    fn draw(&self, base_element: i32, num_elements: i32, num_instances: i32) {
        assert!(self.render_encoder.is_some(), "draw before begin_pass!");
        let render_encoder = self.render_encoder.unwrap();
        assert!(self.index_buffer.is_some());
        let (index_buffer, width, start) = self.index_buffer.unwrap();
        let kind = match width {
            2 => MTLIndexType::UInt16,
            4 => MTLIndexType::UInt32,
            _ => panic!("unsupported index size"),
        };
        let offset = start + base_element as usize * width;
        unsafe {
            msg_send_![render_encoder, drawIndexedPrimitives:MTLPrimitiveType::Triangle
                       indexCount:num_elements as u64
                       indexType:kind
                       indexBuffer:index_buffer
                       indexBufferOffset:offset
                       instanceCount:num_instances as u64
            ];
        }
    }

    fn delete_shader(&mut self, id: ShaderId) {
        let s = &mut self.shaders[id.0];
        if !s.vertex_function.is_null() {
            unsafe {
                msg_send_![s.vertex_function, release];
                msg_send_![s.fragment_function, release];
            }
            s.vertex_function = nil;
        }
    }
    fn delete_pipeline(&mut self, id: Pipeline) {
        let p = &mut self.pipelines[id.0];
        if !p.descriptor.is_null() {
            unsafe {
                for state in p.states {
                    if !state.is_null() { msg_send_![state, release]; }
                }
                msg_send_![p.descriptor, release];
                msg_send_![p.depth_stencil_state, release];
            }
            p.descriptor = nil;
        }
    }
    // Screenshots and paused-game backgrounds are the only synchronous reads.
    fn capture_rgba(&mut self) -> (u32, u32, Vec<u8>) {
        self.flush_window_clear();
        self.finish_pending(false);
        assert!(self.render_encoder.is_none());
        unsafe {
            let drawable: ObjcId = msg_send![self.view, currentDrawable];
            let texture: ObjcId = msg_send![drawable, texture];
            let width: u64 = msg_send![texture, width];
            let height: u64 = msg_send![texture, height];
            let stride = (4 * width + 255) & !255;
            let bytes = stride * height;
            let buffer: ObjcId = msg_send![self.device,newBufferWithLength:bytes options:MTLResourceOptions::StorageModeShared];
            assert!(!buffer.is_null());
            let cb = self.command_buffer.take().unwrap_or_else(|| msg_send_![self.command_queue, commandBuffer]);
            let encoder = msg_send_![cb, blitCommandEncoder];
            let origin = MTLOrigin { x: 0, y: 0, z: 0 };
            let size = MTLSize { width, height, depth: 1 };
            msg_send_![encoder,copyFromTexture:texture sourceSlice:0u64 sourceLevel:0u64 sourceOrigin:origin sourceSize:size toBuffer:buffer destinationOffset:0u64 destinationBytesPerRow:stride destinationBytesPerImage:bytes];
            msg_send_![encoder, endEncoding];
            msg_send_![cb, commit];
            msg_send_![cb, waitUntilCompleted];
            let ptr: *const u8 = msg_send![buffer, contents];
            let mut rgba = Vec::with_capacity((width * height * 4) as usize);
            // Macroquad Image::export_png and the pause overlay expect bottom-up rows.
            for row in std::slice::from_raw_parts(ptr, bytes as usize).chunks_exact(stride as usize).rev() {
                rgba.extend_from_slice(&row[..width as usize * 4]);
            }
            for pixel in rgba.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            msg_send_![buffer, release];
            self.command_buffer = Some(msg_send_![self.command_queue, commandBuffer]);
            self.current_ub_offset = 0;
            (width as _, height as _, rgba)
        }
    }
    fn commit_frame(&mut self) {
        self.flush_window_clear();
        self.finish_pending(self.target.is_none());
        let Some(cb) = self.command_buffer.take() else { return };
        unsafe {
            let drawable: ObjcId = msg_send!(self.view, currentDrawable);
            if !drawable.is_null() {
                msg_send_![cb,presentDrawable:drawable];
            }
            #[cfg(target_os = "ios")]
            if let Some(stats) = &mut self.counters {
                let () = msg_send![self.view, traceCommands:cb passes:stats.passes uploads:stats.upload_bytes];
                *stats = FrameCounters::default();
            }
            if self.current_ub_offset != 0 {
                self.submitted[self.current_frame_index] = msg_send_![cb, retain];
                self.current_frame_index = (self.current_frame_index + 1) % NUM_INFLIGHT_FRAMES;
            }
            msg_send_![cb, commit];
        }
        self.current_ub_offset = 0;
        self.current_pipeline = None;
    }
}
