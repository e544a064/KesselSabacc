#![allow(unused_parens)]

//! Tiny 2D vector renderer for the game table. Every primitive is an anti-aliased
//! signed-distance shape (rounded rectangle, ellipse, capsule segment) drawn as one
//! instanced draw call, back to front. Text and widgets are drawn by egui on top.

use bytemuck::Pod;
use bytemuck::Zeroable;
use wgpu::util::DeviceExt;

/// sRGB colour with straight alpha, values in 0..=1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
	pub r: f32,
	pub g: f32,
	pub b: f32,
	pub a: f32,
}

impl Color {
	pub const fn rgb(r: f32, g: f32, b: f32) -> Color {
		Color { r, g, b, a: 1.0 }
	}

	pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Color {
		Color { r, g, b, a }
	}

	pub fn with_alpha(self, a: f32) -> Color {
		Color { a, ..self }
	}

	pub fn mix(self, other: Color, t: f32) -> Color {
		let t = t.clamp(0.0, 1.0);
		Color {
			r: self.r + (other.r - self.r) * t,
			g: self.g + (other.g - self.g) * t,
			b: self.b + (other.b - self.b) * t,
			a: self.a + (other.a - self.a) * t,
		}
	}

	fn linear(self) -> [f32; 4] {
		[to_linear(self.r), to_linear(self.g), to_linear(self.b), self.a]
	}
}

fn to_linear(channel: f32) -> f32 {
	let c = channel.clamp(0.0, 1.0);
	if c <= 0.04045 {
		c / 12.92
	} else {
		((c + 0.055) / 1.055).powf(2.4)
	}
}

/// A drawable primitive. Coordinates are logical points (mouse/touch coordinates).
#[derive(Clone, Copy, Debug)]
pub enum Shape {
	RoundRect { center: [f32; 2], half: [f32; 2], radius: f32, color: Color },
	Ellipse { center: [f32; 2], radii: [f32; 2], color: Color },
	Segment { from: [f32; 2], to: [f32; 2], thickness: f32, color: Color },
}

impl Shape {
	pub fn round_rect(center: [f32; 2], half: [f32; 2], radius: f32, color: Color) -> Shape {
		Shape::RoundRect { center, half, radius, color }
	}

	pub fn rect(center: [f32; 2], size: [f32; 2], radius: f32, color: Color) -> Shape {
		Shape::RoundRect { center, half: [size[0] * 0.5, size[1] * 0.5], radius, color }
	}

	pub fn ellipse(center: [f32; 2], radii: [f32; 2], color: Color) -> Shape {
		Shape::Ellipse { center, radii, color }
	}

	pub fn circle(center: [f32; 2], radius: f32, color: Color) -> Shape {
		Shape::Ellipse { center, radii: [radius, radius], color }
	}

	pub fn segment(from: [f32; 2], to: [f32; 2], thickness: f32, color: Color) -> Shape {
		Shape::Segment { from, to, thickness, color }
	}
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
	bounds: [f32; 4],
	color: [f32; 4],
	geom: [f32; 4],
	points: [f32; 4],
}

const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
	0 => Float32x4,
	1 => Float32x4,
	2 => Float32x4,
	3 => Float32x4,
];

const INSTANCE_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
	array_stride: std::mem::size_of::<Instance>() as wgpu::BufferAddress,
	step_mode: wgpu::VertexStepMode::Instance,
	attributes: &INSTANCE_ATTRIBUTES,
};

fn pad_for_feather(feather: f32) -> f32 {
	feather * 1.5 + 0.5
}

fn instance_of(shape: &Shape, feather: f32) -> Instance {
	let pad = pad_for_feather(feather);
	let color = match shape {
		Shape::RoundRect { color, .. }
		| Shape::Ellipse { color, .. }
		| Shape::Segment { color, .. } => color.linear(),
	};
	match *shape {
		Shape::RoundRect { center, half, radius, .. } => {
			let radius = radius.clamp(0.0, half[0].min(half[1]));
			Instance {
				bounds: [
					center[0] - half[0] - pad,
					center[1] - half[1] - pad,
					center[0] + half[0] + pad,
					center[1] + half[1] + pad,
				],
				color,
				geom: [0.0, radius, 0.0, 0.0],
				points: [center[0], center[1], half[0].max(0.0), half[1].max(0.0)],
			}
		}
		Shape::Ellipse { center, radii, .. } => {
			let rx = radii[0].max(0.0);
			let ry = radii[1].max(0.0);
			Instance {
				bounds: [
					center[0] - rx - pad,
					center[1] - ry - pad,
					center[0] + rx + pad,
					center[1] + ry + pad,
				],
				color,
				geom: [1.0, 0.0, 0.0, 0.0],
				points: [center[0], center[1], rx.max(0.001), ry.max(0.001)],
			}
		}
		Shape::Segment { from, to, thickness, .. } => {
			let half = (thickness * 0.5).max(0.05);
			Instance {
				bounds: [
					from[0].min(to[0]) - half - pad,
					from[1].min(to[1]) - half - pad,
					from[0].max(to[0]) + half + pad,
					from[1].max(to[1]) + half + pad,
				],
				color,
				geom: [2.0, half, 0.0, 0.0],
				points: [from[0], from[1], to[0], to[1]],
			}
		}
	}
}

const SHADER: &str = r#"
struct Globals {
	viewport: vec4<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;

struct Instance {
	@location(0) bounds: vec4<f32>,
	@location(1) color: vec4<f32>,
	@location(2) geom: vec4<f32>,
	@location(3) points: vec4<f32>,
};

struct VsOut {
	@builtin(position) pos: vec4<f32>,
	@location(0) local: vec2<f32>,
	@location(1) color: vec4<f32>,
	@location(2) geom: vec4<f32>,
	@location(3) points: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: Instance) -> VsOut {
	let corner = array<vec2<f32>, 6>(
		vec2<f32>(0.0, 0.0),
		vec2<f32>(1.0, 0.0),
		vec2<f32>(0.0, 1.0),
		vec2<f32>(0.0, 1.0),
		vec2<f32>(1.0, 0.0),
		vec2<f32>(1.0, 1.0),
	);
	let c = corner[vi];
	let logical = mix(inst.bounds.xy, inst.bounds.zw, c);
	let ndc = vec2<f32>(
		logical.x / globals.viewport.x * 2.0 - 1.0,
		1.0 - logical.y / globals.viewport.y * 2.0,
	);
	var out: VsOut;
	out.pos = vec4<f32>(ndc, 0.0, 1.0);
	out.local = logical;
	out.color = inst.color;
	out.geom = inst.geom;
	out.points = inst.points;
	return out;
}

fn sd_round_rect(p: vec2<f32>, center: vec2<f32>, half: vec2<f32>, radius: f32) -> f32 {
	let q = abs(p - center) - (half - vec2<f32>(radius, radius));
	return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

fn sd_ellipse(p: vec2<f32>, center: vec2<f32>, radii: vec2<f32>) -> f32 {
	let d = (p - center) / radii;
	let k0 = length(d);
	let k1 = length(d / radii);
	if (k1 < 0.00001) {
		return -min(radii.x, radii.y);
	}
	return k0 * (k0 - 1.0) / k1;
}

fn sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, half_thickness: f32) -> f32 {
	let pa = p - a;
	let ba = b - a;
	let h = clamp(dot(pa, ba) / max(dot(ba, ba), 0.0001), 0.0, 1.0);
	return length(pa - ba * h) - half_thickness;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
	let kind = i32(in.geom.x + 0.5);
	var d: f32;
	if (kind == 0) {
		d = sd_round_rect(in.local, in.points.xy, in.points.zw, in.geom.y);
	} else if (kind == 1) {
		d = sd_ellipse(in.local, in.points.xy, in.points.zw);
	} else {
		d = sd_segment(in.local, in.points.xy, in.points.zw, in.geom.y);
	}
	let aa = max(fwidth(d), 0.0001);
	let coverage = clamp(0.5 - d / aa, 0.0, 1.0);
	if (coverage <= 0.001) {
		discard;
	}
	let alpha = in.color.a * coverage;
	// Premultiplied output for ONE / ONE_MINUS_SRC_ALPHA blending.
	return vec4<f32>(in.color.rgb * alpha, alpha);
}
"#;

/// Draws a frame's worth of shapes into a render pass. Call `draw` once per frame.
pub struct SceneRenderer {
	pipeline: wgpu::RenderPipeline,
	globals: wgpu::Buffer,
	bind_group: wgpu::BindGroup,
	instances: wgpu::Buffer,
	capacity: usize,
	scratch: Vec<Instance>,
}

impl SceneRenderer {
	pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> SceneRenderer {
		let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
			label: Some("kessel scene shader"),
			source: wgpu::ShaderSource::Wgsl(SHADER.into()),
		});
		let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
			label: Some("kessel scene globals layout"),
			entries: &[wgpu::BindGroupLayoutEntry {
				binding: 0,
				visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
				ty: wgpu::BindingType::Buffer {
					ty: wgpu::BufferBindingType::Uniform,
					has_dynamic_offset: false,
					min_binding_size: None,
				},
				count: None,
			}],
		});
		let globals = device.create_buffer(&wgpu::BufferDescriptor {
			label: Some("kessel scene globals"),
			size: 16,
			usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
			mapped_at_creation: false,
		});
		let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
			label: Some("kessel scene globals bind group"),
			layout: &bind_group_layout,
			entries: &[wgpu::BindGroupEntry {
				binding: 0,
				resource: globals.as_entire_binding(),
			}],
		});
		let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
			label: Some("kessel scene pipeline layout"),
			bind_group_layouts: &[Some(&bind_group_layout)],
			immediate_size: 0,
		});
		let blend = wgpu::BlendState {
			color: wgpu::BlendComponent {
				src_factor: wgpu::BlendFactor::One,
				dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
				operation: wgpu::BlendOperation::Add,
			},
			alpha: wgpu::BlendComponent {
				src_factor: wgpu::BlendFactor::One,
				dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
				operation: wgpu::BlendOperation::Add,
			},
		};
		let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
			label: Some("kessel scene pipeline"),
			layout: Some(&pipeline_layout),
			vertex: wgpu::VertexState {
				module: &shader,
				entry_point: Some("vs_main"),
				compilation_options: wgpu::PipelineCompilationOptions::default(),
				buffers: &[Some(INSTANCE_LAYOUT)],
			},
			primitive: wgpu::PrimitiveState {
				topology: wgpu::PrimitiveTopology::TriangleList,
				strip_index_format: None,
				front_face: wgpu::FrontFace::Ccw,
				cull_mode: None,
				polygon_mode: wgpu::PolygonMode::Fill,
				unclipped_depth: false,
				conservative: false,
			},
			depth_stencil: None,
			multisample: wgpu::MultisampleState::default(),
			fragment: Some(wgpu::FragmentState {
				module: &shader,
				entry_point: Some("fs_main"),
				compilation_options: wgpu::PipelineCompilationOptions::default(),
				targets: &[Some(wgpu::ColorTargetState {
					format,
					blend: Some(blend),
					write_mask: wgpu::ColorWrites::ALL,
				})],
			}),
			multiview_mask: None,
			cache: None,
		});
		let capacity = 2048usize;
		let instances = create_instance_buffer(device, capacity);
		SceneRenderer {
			pipeline,
			globals,
			bind_group,
			instances,
			capacity,
			scratch: Vec::with_capacity(capacity),
		}
	}

	/// Upload shapes and draw them into `pass`.
	///
	/// `viewport` is the logical size (points); `pixels_per_point` is physical pixels per point
	/// and controls the anti-aliasing width.
	pub fn draw(
		&mut self,
		device: &wgpu::Device,
		queue: &wgpu::Queue,
		pass: &mut wgpu::RenderPass<'_>,
		shapes: &[Shape],
		viewport: [f32; 2],
		pixels_per_point: f32,
	) {
		if shapes.is_empty() || viewport[0] <= 0.0 || viewport[1] <= 0.0 {
			return;
		}
		let feather = 1.25 / pixels_per_point.max(0.1);
		let globals: [f32; 4] = [viewport[0], viewport[1], feather, 0.0];
		queue.write_buffer(&self.globals, 0, bytemuck::cast_slice(&globals));
		self.scratch.clear();
		for shape in shapes {
			self.scratch.push(instance_of(shape, feather));
		}
		if self.scratch.len() > self.capacity {
			let mut capacity = self.capacity;
			while capacity < self.scratch.len() {
				capacity *= 2;
			}
			self.instances = create_instance_buffer(device, capacity);
			self.capacity = capacity;
		}
		queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&self.scratch));
		pass.set_pipeline(&self.pipeline);
		pass.set_bind_group(0, &self.bind_group, &[]);
		pass.set_vertex_buffer(0, self.instances.slice(..));
		pass.draw(0..6, 0..self.scratch.len() as u32);
	}
}

fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
	let size = (capacity * std::mem::size_of::<Instance>()) as wgpu::BufferAddress;
	device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
		label: Some("kessel scene instances"),
		contents: &vec![0u8; size as usize],
		usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
	})
}
