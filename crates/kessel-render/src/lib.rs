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
	/// Convex polygon in clockwise screen order. `radius` dilates the polygon with rounded corners.
	Polygon { points: [[f32; 2]; 6], count: u8, radius: f32, color: Color },
	/// Circular segment of the disk kept below the horizontal line `top`.
	CircleCap { center: [f32; 2], radius: f32, top: f32, color: Color },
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

	pub fn circle_cap(center: [f32; 2], radius: f32, top: f32, color: Color) -> Shape {
		Shape::CircleCap { center, radius, top, color }
	}

	pub fn polygon(points: &[[f32; 2]], radius: f32, color: Color) -> Shape {
		debug_assert!(points.len() >= 3 && points.len() <= 6);
		let count = points.len().min(6);
		let mut stored = [[0.0; 2]; 6];
		stored[..count].copy_from_slice(&points[..count]);
		Shape::Polygon { points: stored, count: count as u8, radius, color }
	}
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
	bounds: [f32; 4],
	color: [f32; 4],
	geom: [f32; 4],
	points: [f32; 4],
	poly_a: [f32; 4],
	poly_b: [f32; 4],
	poly_c: [f32; 4],
}

const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
	0 => Float32x4,
	1 => Float32x4,
	2 => Float32x4,
	3 => Float32x4,
	4 => Float32x4,
	5 => Float32x4,
	6 => Float32x4,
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
		| Shape::Segment { color, .. }
		| Shape::Polygon { color, .. }
		| Shape::CircleCap { color, .. } => color.linear(),
	};
	let empty = [0.0; 4];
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
				poly_a: empty,
				poly_b: empty,
				poly_c: empty,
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
				poly_a: empty,
				poly_b: empty,
				poly_c: empty,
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
				poly_a: empty,
				poly_b: empty,
				poly_c: empty,
			}
		}
		Shape::Polygon { points, count, radius, .. } => {
			let count = usize::from(count).min(6).max(3);
			let mut min_x = f32::INFINITY;
			let mut min_y = f32::INFINITY;
			let mut max_x = f32::NEG_INFINITY;
			let mut max_y = f32::NEG_INFINITY;
			for point in &points[..count] {
				min_x = min_x.min(point[0]);
				min_y = min_y.min(point[1]);
				max_x = max_x.max(point[0]);
				max_y = max_y.max(point[1]);
			}
			let grow = pad + radius;
			Instance {
				bounds: [min_x - grow, min_y - grow, max_x + grow, max_y + grow],
				color,
				geom: [3.0, radius, count as f32, 0.0],
				points: empty,
				poly_a: [points[0][0], points[0][1], points[1][0], points[1][1]],
				poly_b: [points[2][0], points[2][1], points[3][0], points[3][1]],
				poly_c: [points[4][0], points[4][1], points[5][0], points[5][1]],
			}
		}
		Shape::CircleCap { center, radius, top, .. } => {
			let radius = radius.max(0.0);
			let bottom = center[1] + radius;
			let min_y = top.min(bottom);
			Instance {
				bounds: [
					center[0] - radius - pad,
					min_y - pad,
					center[0] + radius + pad,
					bottom + pad,
				],
				color,
				geom: [4.0, top, 0.0, 0.0],
				points: [center[0], center[1], radius, 0.0],
				poly_a: empty,
				poly_b: empty,
				poly_c: empty,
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
	@location(4) poly_a: vec4<f32>,
	@location(5) poly_b: vec4<f32>,
	@location(6) poly_c: vec4<f32>,
};

struct VsOut {
	@builtin(position) pos: vec4<f32>,
	@location(0) local: vec2<f32>,
	@location(1) color: vec4<f32>,
	@location(2) geom: vec4<f32>,
	@location(3) points: vec4<f32>,
	@location(4) poly_a: vec4<f32>,
	@location(5) poly_b: vec4<f32>,
	@location(6) poly_c: vec4<f32>,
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
	out.poly_a = inst.poly_a;
	out.poly_b = inst.poly_b;
	out.poly_c = inst.poly_c;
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

fn sd_polygon(p: vec2<f32>, verts: array<vec2<f32>, 6>, count: i32) -> f32 {
	var min_d2: f32 = 1.0e20;
	var inside: bool = false;
	for (var i = 0; i < count; i = i + 1) {
		let a = verts[i];
		let b = verts[(i + 1) % count];
		let e = b - a;
		let w = p - a;
		let t = clamp(dot(w, e) / max(dot(e, e), 0.000001), 0.0, 1.0);
		let q = w - e * t;
		min_d2 = min(min_d2, dot(q, q));
		if ((a.y > p.y) != (b.y > p.y)) {
			let cross_x = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
			if (p.x < cross_x) {
				inside = !inside;
			}
		}
	}
	let dist = sqrt(min_d2);
	return select(dist, -dist, inside);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
	let kind = i32(in.geom.x + 0.5);
	var d: f32;
	if (kind == 0) {
		d = sd_round_rect(in.local, in.points.xy, in.points.zw, in.geom.y);
	} else if (kind == 1) {
		d = sd_ellipse(in.local, in.points.xy, in.points.zw);
	} else if (kind == 2) {
		d = sd_segment(in.local, in.points.xy, in.points.zw, in.geom.y);
	} else if (kind == 3) {
		let verts = array<vec2<f32>, 6>(
			in.poly_a.xy,
			in.poly_a.zw,
			in.poly_b.xy,
			in.poly_b.zw,
			in.poly_c.xy,
			in.poly_c.zw,
		);
		d = sd_polygon(in.local, verts, i32(in.geom.z + 0.5)) - in.geom.y;
	} else {
		let circle_d = length(in.local - in.points.xy) - in.points.z;
		d = max(circle_d, in.geom.y - in.local.y);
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

/// Offscreen colour target plus a full-screen linear blit pipeline.
/// Used for lower-resolution rendering on mobile GPUs and software rasterizers.
pub struct ScaledTarget {
	pipeline: wgpu::RenderPipeline,
	bind_group_layout: wgpu::BindGroupLayout,
	sampler: wgpu::Sampler,
	texture: wgpu::Texture,
	view: wgpu::TextureView,
	bind_group: wgpu::BindGroup,
	width: u32,
	height: u32,
}

impl ScaledTarget {
	pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, width: u32, height: u32) -> ScaledTarget {
		let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
			label: Some("kessel blit shader"),
			source: wgpu::ShaderSource::Wgsl(BLIT_SHADER.into()),
		});
		let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
			label: Some("kessel blit bind group layout"),
			entries: &[
				wgpu::BindGroupLayoutEntry {
					binding: 0,
					visibility: wgpu::ShaderStages::FRAGMENT,
					ty: wgpu::BindingType::Texture {
						sample_type: wgpu::TextureSampleType::Float { filterable: true },
						view_dimension: wgpu::TextureViewDimension::D2,
						multisampled: false,
					},
					count: None,
				},
				wgpu::BindGroupLayoutEntry {
					binding: 1,
					visibility: wgpu::ShaderStages::FRAGMENT,
					ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
					count: None,
				},
			],
		});
		let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
			label: Some("kessel blit pipeline layout"),
			bind_group_layouts: &[Some(&bind_group_layout)],
			immediate_size: 0,
		});
		let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
			label: Some("kessel blit pipeline"),
			layout: Some(&pipeline_layout),
			vertex: wgpu::VertexState {
				module: &shader,
				entry_point: Some("vs_main"),
				compilation_options: wgpu::PipelineCompilationOptions::default(),
				buffers: &[],
			},
			primitive: wgpu::PrimitiveState::default(),
			fragment: Some(wgpu::FragmentState {
				module: &shader,
				entry_point: Some("fs_main"),
				compilation_options: wgpu::PipelineCompilationOptions::default(),
				targets: &[Some(wgpu::ColorTargetState {
					format,
					blend: None,
					write_mask: wgpu::ColorWrites::ALL,
				})],
			}),
			depth_stencil: None,
			multisample: wgpu::MultisampleState::default(),
			multiview_mask: None,
			cache: None,
		});
		let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
			label: Some("kessel blit sampler"),
			mag_filter: wgpu::FilterMode::Linear,
			min_filter: wgpu::FilterMode::Linear,
			..Default::default()
		});
		let texture = create_target_texture(device, format, width, height);
		let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
		let bind_group = create_target_bind_group(device, &bind_group_layout, &view, &sampler);
		ScaledTarget {
			pipeline,
			bind_group_layout,
			sampler,
			texture,
			view,
			bind_group,
			width,
			height,
		}
	}

	pub fn resize(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat, width: u32, height: u32) {
		if width == self.width && height == self.height {
			return;
		}
		self.texture = create_target_texture(device, format, width, height);
		self.view = self.texture.create_view(&wgpu::TextureViewDescriptor::default());
		self.bind_group = create_target_bind_group(
			device,
			&self.bind_group_layout,
			&self.view,
			&self.sampler,
		);
		self.width = width;
		self.height = height;
	}

	pub fn view(&self) -> &wgpu::TextureView {
		&self.view
	}

	pub fn size(&self) -> [u32; 2] {
		[self.width, self.height]
	}

	pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
		pass.set_pipeline(&self.pipeline);
		pass.set_bind_group(0, &self.bind_group, &[]);
		pass.draw(0..3, 0..1);
	}
}

fn create_target_texture(
	device: &wgpu::Device,
	format: wgpu::TextureFormat,
	width: u32,
	height: u32,
) -> wgpu::Texture {
	device.create_texture(&wgpu::TextureDescriptor {
		label: Some("kessel scaled target"),
		size: wgpu::Extent3d { width: width.max(1), height: height.max(1), depth_or_array_layers: 1 },
		mip_level_count: 1,
		sample_count: 1,
		dimension: wgpu::TextureDimension::D2,
		format,
		usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
		view_formats: &[],
	})
}

fn create_target_bind_group(
	device: &wgpu::Device,
	layout: &wgpu::BindGroupLayout,
	view: &wgpu::TextureView,
	sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
	device.create_bind_group(&wgpu::BindGroupDescriptor {
		label: Some("kessel blit bind group"),
		layout,
		entries: &[
			wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) },
			wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
		],
	})
}

const BLIT_SHADER: &str = r#"
struct VertexOut {
	@builtin(position) position: vec4<f32>,
	@location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VertexOut {
	var positions = array<vec2<f32>, 3>(
		vec2<f32>(-1.0, -1.0),
		vec2<f32>(3.0, -1.0),
		vec2<f32>(-1.0, 3.0),
	);
	let position = positions[index];
	var out: VertexOut;
	out.position = vec4<f32>(position, 0.0, 1.0);
	out.uv = vec2<f32>(position.x * 0.5 + 0.5, 0.5 - position.y * 0.5);
	return out;
}

@group(0) @binding(0) var source_texture: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
	return textureSample(source_texture, source_sampler, in.uv);
}
"#;
