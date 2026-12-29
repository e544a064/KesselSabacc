use egui::Align2;
use egui::Color32;
use egui::FontId;
use egui::Painter;
use kessel_core::Card;
use kessel_core::CardKind;
use kessel_core::Family;
use kessel_core::ShiftToken;
use kessel_render::Color;
use kessel_render::Shape;

// ---- palette (sRGB) -------------------------------------------------------------

pub const FELT: Color = Color::rgb(0.045, 0.085, 0.095);
pub const FELT_LIGHT: Color = Color::rgb(0.075, 0.135, 0.135);
pub const PANEL: Color = Color::rgba(0.085, 0.105, 0.15, 0.86);
pub const GOLD: Color = Color::rgb(0.90, 0.71, 0.34);
pub const GOLD_SOFT: Color = Color::rgba(0.90, 0.71, 0.34, 0.55);
pub const GOLD_DIM: Color = Color::rgb(0.45, 0.36, 0.20);
pub const CREAM: Color = Color::rgb(0.94, 0.90, 0.80);
pub const INK: Color = Color::rgb(0.11, 0.10, 0.09);
pub const BLOOD: Color = Color::rgb(0.80, 0.17, 0.20);
pub const DANGER: Color = Color::rgb(0.95, 0.38, 0.32);
pub const GOOD: Color = Color::rgb(0.46, 0.84, 0.58);
pub const TEXT_DIM: Color = Color::rgb(0.62, 0.66, 0.74);
pub const WHITE: Color = Color::rgb(0.96, 0.96, 0.96);

const CARD_ASPECT: f32 = 0.6843;
const CARD_TOP_RATIO: f32 = 0.411;
const CARD_CORNER_HALF: f32 = 0.0882;
const CARD_BORDER_HALF: f32 = 0.0510;
const CARD_BODY_X: f32 = 0.839;
const CARD_BODY_Y: f32 = 0.7863;
const CARD_BODY_RADIUS_HALF: f32 = 0.102;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CardStyle {
	#[default]
	Reference,
	Legible,
}

const CARD_PAPER: Color = Color::rgb(0.855, 0.859, 0.827);
const CARD_SAND: Color = Color::rgb(0.792, 0.600, 0.329);
const CARD_BLOOD: Color = Color::rgb(0.596, 0.310, 0.235);
pub(crate) const CARD_BACK_SAND: Color = Color::rgb(0.867, 0.616, 0.263);
pub(crate) const CARD_BACK_BLOOD: Color = Color::rgb(0.576, 0.267, 0.200);
const CARD_BACK_INK: Color = Color::rgb(0.129, 0.075, 0.063);

pub fn c32(color: Color) -> Color32 {
	Color32::from_rgba_unmultiplied(
		(color.r.clamp(0.0, 1.0) * 255.0) as u8,
		(color.g.clamp(0.0, 1.0) * 255.0) as u8,
		(color.b.clamp(0.0, 1.0) * 255.0) as u8,
		(color.a.clamp(0.0, 1.0) * 255.0) as u8,
	)
}

pub fn family_name(family: Family) -> &'static str {
	match family {
		Family::Sand => "SAND",
		Family::Blood => "BLOOD",
	}
}

pub fn card_name(card: &Card) -> String {
	match card.kind {
		CardKind::Number(_) => format!("{} {}", card.label(), family_name(card.family).to_lowercase()),
		CardKind::Imposter => format!("Imposter ({})", card.family.name().to_lowercase()),
		CardKind::Sylop => format!("Sylop ({})", card.family.name().to_lowercase()),
	}
}

pub fn token_abbrev(token: ShiftToken) -> &'static str {
	match token {
		ShiftToken::FreeDraw => "FD",
		ShiftToken::Refund => "R2",
		ShiftToken::ExtraRefund => "R3",
		ShiftToken::GeneralTariff => "GT",
		ShiftToken::TargetTariff => "TT",
		ShiftToken::Embargo => "EM",
		ShiftToken::Markdown => "MD",
		ShiftToken::Immunity => "IM",
		ShiftToken::GeneralAudit => "GA",
		ShiftToken::TargetAudit => "TA",
		ShiftToken::MajorFraud => "MF",
		ShiftToken::Embezzlement => "EZ",
		ShiftToken::CookTheBooks => "CB",
		ShiftToken::Exhaustion => "EX",
		ShiftToken::DirectTransaction => "DT",
		ShiftToken::PrimeSabacc => "PS",
	}
}

// ---- text overlay ----------------------------------------------------------------

/// A line of text painted by egui on top of the wgpu scene, in logical screen points.
#[derive(Clone, Debug)]
pub struct SceneText {
	pub pos: [f32; 2],
	pub text: String,
	pub size: f32,
	pub color: Color32,
	pub align: Align2,
}

impl SceneText {
	pub fn new(pos: [f32; 2], text: impl Into<String>, size: f32, color: Color, align: Align2) -> SceneText {
		SceneText { pos, text: text.into(), size, color: c32(color), align }
	}
}

pub fn paint_texts(painter: &Painter, texts: &[SceneText]) {
	for text in texts {
		painter.text(text.pos.into(), text.align, &text.text, FontId::proportional(text.size), text.color);
	}
}

// ---- cards -----------------------------------------------------------------------

fn push_digit_block(
	out: &mut Vec<Shape>,
	center: [f32; 2],
	flip: f32,
	gy: f32,
	dx: f32,
	dy: f32,
	size: [f32; 2],
	radius: f32,
	color: Color,
) {
	out.push(Shape::rect(
		[center[0] + flip * dx, center[1] + flip * (gy + dy)],
		size,
		radius,
		color,
	));
}

fn draw_card_digit(
	out: &mut Vec<Shape>,
	center: [f32; 2],
	card_w: f32,
	card_h: f32,
	value: u8,
	color: Color,
	flipped: bool,
	gy: f32,
) {
	let gw = card_w * 0.077;
	let gh = card_h * 0.057;
	let tv = card_w * 0.020;
	let th = card_h * 0.0118;
	let radius = card_w * 0.005;
	let gap = card_w * 0.0115;
	let flip = if flipped { -1.0 } else { 1.0 };
	let row = gh * 0.5 - th * 0.5;
	let left_stem = -gw * 0.5 + tv * 0.5;
	let right_stem = gw * 0.5 - tv * 0.5;
	let mut block = |dx: f32, dy: f32, width: f32, height: f32| {
		push_digit_block(
			out,
			center,
			flip,
			gy,
			dx,
			dy,
			[width, height],
			radius,
			color,
		);
	};
	match value {
		1 => {
			block(0.0, 0.0, tv, gh);
			block(-(gw - tv) * 0.25, -row, (gw + tv) * 0.5, th);
			block(0.0, row, gw, th);
		}
		2 => {
			block(0.0, -row, gw, th);
			block(0.0, 0.0, gw, th);
			block(0.0, row, gw, th);
			block(right_stem, -row * 0.5, tv, row);
		}
		3 => {
			block(0.0, -row, gw, th);
			block(0.0, row, gw, th);
			block(right_stem, 0.0, tv, gh);
			let width = gw - tv - gap;
			block(-gw * 0.5 + width * 0.5, 0.0, width, th);
		}
		4 => {
			block(left_stem, -gh * 0.25, tv, gh * 0.5);
			block(right_stem, 0.0, tv, gh);
			block(0.0, 0.0, gw, th);
		}
		5 => {
			block(0.0, -row, gw, th);
			block(0.0, 0.0, gw, th);
			block(0.0, row, gw, th);
			block(right_stem, row * 0.5, tv, row);
		}
		6 => {
			block(0.0, -row, gw, th);
			block(0.0, 0.0, gw, th);
			block(0.0, row, gw, th);
			block(left_stem, row * 0.5, tv, row);
			block(right_stem, row * 0.5, tv, row);
		}
		_ => {}
	}
}

/// Shared card silhouette geometry derived from a card slot size.
#[derive(Clone, Copy)]
pub(crate) struct CardGeometry {
	pub half: [f32; 2],
	pub radius: f32,
	pub top_x: f32,
}

pub(crate) fn card_geometry(size: [f32; 2]) -> CardGeometry {
	let h = size[1];
	let width = size[0].min(h * CARD_ASPECT);
	let half = [width * 0.5, h * 0.5];
	CardGeometry {
		half,
		radius: half[1] * CARD_CORNER_HALF,
		top_x: half[0] * CARD_TOP_RATIO,
	}
}

/// Draws the card silhouette expanded uniformly outward by `pad`.
pub(crate) fn push_card_silhouette(
	out: &mut Vec<Shape>,
	center: [f32; 2],
	geometry: CardGeometry,
	pad: f32,
	color: Color,
) {
	push_rounded_hex(
		out,
		center,
		[geometry.half[0] + pad, geometry.half[1] + pad],
		geometry.radius + pad,
		geometry.top_x,
		color,
	);
}

/// Draw one card. `size` is [width, height]; `alpha` fades the whole card.
/// `squash` (<1) simulates the card turning around its vertical axis during a flip.
pub fn draw_card(
	out: &mut Vec<Shape>,
	texts: &mut Vec<SceneText>,
	center: [f32; 2],
	size: [f32; 2],
	face: Option<Card>,
	face_up: bool,
	alpha: f32,
	squash: f32,
	ui_scale: f32,
	style: CardStyle,
) {
	if alpha <= 0.01 || squash.abs() <= 0.02 {
		return;
	}
	push_card_shadow(out, center, size, alpha, squash);
	draw_card_body(out, texts, center, size, face, face_up, alpha, squash, ui_scale, style);
}

pub fn draw_card_shadow(out: &mut Vec<Shape>, center: [f32; 2], size: [f32; 2], alpha: f32) {
	push_card_shadow(out, center, size, alpha, 1.0);
}

fn push_card_shadow(out: &mut Vec<Shape>, center: [f32; 2], size: [f32; 2], alpha: f32, squash: f32) {
	if alpha <= 0.01 || squash.abs() <= 0.02 {
		return;
	}
	let geometry = card_geometry(size);
	let half = [geometry.half[0] * squash.abs(), geometry.half[1]];
	if half[0] <= 0.05 {
		return;
	}
	push_rounded_hex(
		out,
		[center[0], center[1] + size[1] * 0.035],
		[half[0] * 0.98, half[1] * 0.98],
		geometry.radius,
		geometry.top_x * squash.abs() * 0.98,
		Color::rgba(0.0, 0.0, 0.0, 0.45 * alpha),
	);
}

pub fn draw_card_body(
	out: &mut Vec<Shape>,
	texts: &mut Vec<SceneText>,
	center: [f32; 2],
	size: [f32; 2],
	face: Option<Card>,
	face_up: bool,
	alpha: f32,
	squash: f32,
	ui_scale: f32,
	style: CardStyle,
) {
	let _ = (texts, ui_scale);
	if alpha <= 0.01 || squash.abs() <= 0.02 {
		return;
	}
	let h = size[1];
	let geometry = card_geometry(size);
	let half = [geometry.half[0] * squash.abs(), geometry.half[1]];
	let w = half[0] * 2.0;
	if w <= 0.1 {
		return;
	}
	let radius = geometry.radius;
	let top_x = geometry.top_x * squash.abs();
	let show_face = face_up && squash > 0.0 && face.is_some();
	if !show_face {
		let family = face.map(|card| card.family);
		draw_card_back(out, center, w, h, half, radius, top_x, family, alpha);
		return;
	}
	let card = face.expect("face checked above");
	let (field_base, accent_base) = match card.family {
		Family::Sand => (CARD_PAPER, CARD_SAND),
		Family::Blood => (CARD_BLOOD, CARD_PAPER),
	};
	let field = field_base.with_alpha(alpha);
	let accent = accent_base.with_alpha(alpha);
	push_rounded_hex(out, center, half, radius, top_x, field);
	if squash < 0.35 {
		return;
	}
	let border = half[1] * CARD_BORDER_HALF;
	let half_a = [
		(half[0] - border).max(half[0] * 0.12),
		(half[1] - border).max(0.0),
	];
	let radius_a = (radius - border).max(radius * 0.25);
	let half_b = [half[0] * CARD_BODY_X, half[1] * CARD_BODY_Y];
	let radius_b = half[1] * CARD_BODY_RADIUS_HALF;
	let top_b = half_b[0] * CARD_TOP_RATIO;
	push_rounded_hex(out, center, half_a, radius_a, top_x, accent);
	push_rounded_hex(out, center, half_b, radius_b, top_b, field);
	let inset = half[1] * 0.010;
	let bottom_y_rel = half_b[1];
	let card_left_at_bottom = rounded_hex_left_x(half, radius, top_x, bottom_y_rel);
	let outer_top = [center[0] - half[0] + inset, center[1]];
	let outer_bottom = [center[0] - card_left_at_bottom + inset, center[1] + bottom_y_rel];
	let left_mask = [
		outer_top,
		[center[0], center[1]],
		[center[0], center[1] + bottom_y_rel],
		outer_bottom,
	];
	push_solid_polygon(out, &left_mask, field);
	let right_mask = left_mask.map(|point| [
		2.0 * center[0] - point[0],
		2.0 * center[1] - point[1],
	]);
	push_solid_polygon(out, &right_mask, field);
	let dx_a = (half_a[0] - radius_a - top_x).max(0.01);
	let dy_a = (half_a[1] - radius_a).max(0.01);
	let len_a = (dx_a * dx_a + dy_a * dy_a).sqrt();
	let m = [dy_a / len_a, dx_a / len_a];
	let q_a = -(half_a[0] - radius_a) * m[0] - radius_a;
	let q_b = -(half_b[0] - radius_b) * m[0] - radius_b;
	let thickness = (q_b - q_a).abs().max(1.0);
	let q_mid = (q_a + q_b) * 0.5;
	let point_at_y = |y_rel: f32| -> [f32; 2] {
		let s = (y_rel - m[1] * q_mid) / m[0].max(0.0001);
		[
			center[0] + m[0] * q_mid - m[1] * s,
			center[1] + m[1] * q_mid + m[0] * s,
		]
	};
	let cap_pos = point_at_y(half[1] * 0.012);
	let start_pos = point_at_y(-half[1] * 0.24);
	out.push(Shape::segment(start_pos, cap_pos, thickness, accent));
	let right_start = [
		2.0 * center[0] - start_pos[0],
		2.0 * center[1] - start_pos[1],
	];
	let right_cap = [
		2.0 * center[0] - cap_pos[0],
		2.0 * center[1] - cap_pos[1],
	];
	out.push(Shape::segment(right_start, right_cap, thickness, accent));
	let top_band_y = center[1] - ((half[1] - border) + half_b[1]) * 0.5;
	let bottom_band_y = 2.0 * center[1] - top_band_y;
	draw_card_glyph(
		out,
		[center[0], top_band_y],
		w,
		h,
		card,
		field,
		false,
	);
	draw_card_glyph(
		out,
		[center[0], bottom_band_y],
		w,
		h,
		card,
		field,
		true,
	);
	draw_card_center(out, [center[0], center[1]], w, h, card, accent, field, style);
}

fn draw_card_center(
	out: &mut Vec<Shape>,
	center: [f32; 2],
	w: f32,
	h: f32,
	card: Card,
	accent: Color,
	field: Color,
	style: CardStyle,
) {
	if style == CardStyle::Legible {
		if let CardKind::Number(value) = card.kind {
			let body_w = w * CARD_BODY_X;
			let column = body_w / 3.0;
			let number_x = center[0] - body_w / 6.0;
			let available_w = column * 2.0 * 0.86;
			let scale = (
				available_w / (w * 0.077)
			).min(h * 0.46 / (h * 0.057));
			draw_card_digit(
				out,
				[number_x, center[1]],
				w * scale,
				h * scale,
				value,
				accent,
				false,
				0.0,
			);
			let symbol_x = center[0] + body_w / 3.0;
			let symbol_scale = (column * 0.85 / (w * 0.457)).min(0.62);
			draw_card_symbol(
				out,
				[symbol_x, center[1]],
				w * symbol_scale,
				h * symbol_scale,
				card,
				accent,
				field,
			);
			return;
		}
	}
	draw_card_symbol(out, center, w, h, card, accent, field);
}

fn rounded_hex_left_x(half: [f32; 2], radius: f32, top_half: f32, y_rel: f32) -> f32 {
	let y = y_rel.abs();
	let inner_x = (half[0] - radius).max(0.0);
	let inner_y = (half[1] - radius).max(0.0);
	let side_dx = (inner_x - top_half).max(0.0);
	let len = (side_dx * side_dx + inner_y * inner_y).sqrt().max(0.0001);
	let arc_y = radius * side_dx / len;
	if y <= arc_y {
		(inner_x + (radius * radius - y * y).max(0.0).sqrt()).min(half[0])
	} else if y >= inner_y {
		let dy = y - inner_y;
		top_half + (radius * radius - dy * dy).max(0.0).sqrt()
	} else {
		let side_x = inner_x - side_dx * (y / inner_y.max(0.0001));
		side_x + radius * inner_y / len
	}
}

fn push_rounded_hex(
	out: &mut Vec<Shape>,
	center: [f32; 2],
	half: [f32; 2],
	radius: f32,
	top_half: f32,
	color: Color,
) {
	let radius = radius.max(0.0).min(half[0].min(half[1]));
	let inner_x = (half[0] - radius).max(0.0);
	let inner_y = (half[1] - radius).max(0.0);
	let top_half = top_half.min(half[0]);
	let points = [
		[center[0] - top_half, center[1] - inner_y],
		[center[0] + top_half, center[1] - inner_y],
		[center[0] + inner_x, center[1]],
		[center[0] + top_half, center[1] + inner_y],
		[center[0] - top_half, center[1] + inner_y],
		[center[0] - inner_x, center[1]],
	];
	out.push(Shape::polygon(&points, radius, color));
}

fn push_solid_polygon(out: &mut Vec<Shape>, points: &[[f32; 2]], color: Color) {
	out.push(Shape::polygon(points, 0.0, color));
}

fn push_diamond(out: &mut Vec<Shape>, center: [f32; 2], half: [f32; 2], radius: f32, color: Color) {
	let points = [
		[center[0], center[1] - half[1]],
		[center[0] + half[0], center[1]],
		[center[0], center[1] + half[1]],
		[center[0] - half[0], center[1]],
	];
	out.push(Shape::polygon(&points, radius, color));
}

fn draw_card_glyph(
	out: &mut Vec<Shape>,
	center: [f32; 2],
	w: f32,
	h: f32,
	card: Card,
	color: Color,
	flipped: bool,
) {
	match card.kind {
		CardKind::Number(value) => {
			draw_card_digit(out, center, w, h, value, color, flipped, -h * 0.002);
		}
		CardKind::Imposter => {
			let direction = if flipped { -1.0 } else { 1.0 };
			let bars = [
				(0.059, 0.016, -0.019),
				(0.030, 0.001, 0.0),
				(0.057, -0.0115, 0.019),
			];
			let bar_h = (h * 0.0108).max(0.6);
			for (width, dx, dy) in bars {
				let bar_center = [
					center[0] + direction * dx * w,
					center[1] + direction * dy * h,
				];
				out.push(Shape::rect(
					bar_center,
					[width * w, bar_h],
					w * 0.0025,
					color,
				));
			}
		}
		CardKind::Sylop => {
			out.push(Shape::circle(center, w * 0.034, color));
		}
	}
}

fn push_total_diamond(
	out: &mut Vec<Shape>,
	center: [f32; 2],
	total_half: [f32; 2],
	radius: f32,
	color: Color,
) {
	let inner = [
		(total_half[0] - radius).max(0.0),
		(total_half[1] - radius).max(0.0),
	];
	push_diamond(out, center, inner, radius, color);
}

fn draw_card_symbol(
	out: &mut Vec<Shape>,
	center: [f32; 2],
	w: f32,
	h: f32,
	card: Card,
	accent: Color,
	cut: Color,
) {
	let cx = center[0];
	let cy = center[1];
	match card.kind {
		CardKind::Number(1) => {
			let outer = [
				[cx, cy - h * 0.1965],
				[cx + w * 0.1885, cy + h * 0.05],
				[cx, cy + h * 0.157],
				[cx - w * 0.1885, cy + h * 0.05],
			];
			push_solid_polygon(out, &outer, accent);
			let inner = [
				[cx, cy - h * 0.06],
				[cx + w * 0.066, cy + h * 0.025],
				[cx, cy + h * 0.075],
				[cx - w * 0.066, cy + h * 0.025],
			];
			push_solid_polygon(out, &inner, cut);
		}
		CardKind::Number(2) => {
			let top = w * 0.255;
			let bottom = w * 0.13;
			out.push(Shape::rect(
				[cx, cy - h * 0.095],
				[top, top],
				w * 0.005,
				accent,
			));
			out.push(Shape::rect(
				[cx, cy + h * 0.093],
				[bottom, bottom],
				w * 0.005,
				accent,
			));
		}
		CardKind::Number(3) => {
			let top = [
				[cx, cy - h * 0.152],
				[cx + w * 0.143, cy - h * 0.045],
				[cx - w * 0.143, cy - h * 0.045],
			];
			push_solid_polygon(out, &top, accent);
			let bottom = [
				[cx - w * 0.206, cy - h * 0.028],
				[cx, cy + h * 0.012],
				[cx + w * 0.206, cy - h * 0.028],
				[cx + w * 0.06, cy + h * 0.118],
				[cx - w * 0.06, cy + h * 0.118],
			];
			push_solid_polygon(out, &bottom, accent);
		}
		CardKind::Number(4) => {
			let outer = [
				[cx, cy - h * 0.157],
				[cx + w * 0.2285, cy],
				[cx, cy + h * 0.16],
				[cx - w * 0.2285, cy],
			];
			push_solid_polygon(out, &outer, accent);
			let side = w * 0.158;
			out.push(Shape::rect([cx, cy], [side, side], 0.0, cut));
		}
		CardKind::Number(5) => {
			let hex = [
				[cx - w * 0.113, cy - h * 0.129],
				[cx + w * 0.113, cy - h * 0.129],
				[cx + w * 0.217, cy],
				[cx + w * 0.113, cy + h * 0.129],
				[cx - w * 0.113, cy + h * 0.129],
				[cx - w * 0.217, cy],
			];
			push_solid_polygon(out, &hex, accent);
			let hole = [
				[cx + w * 0.045, cy - h * 0.123],
				[cx + w * 0.074, cy],
				[cx - w * 0.035, cy + h * 0.123],
				[cx - w * 0.068, cy],
			];
			push_solid_polygon(out, &hole, cut);
		}
		CardKind::Number(6) => {
			let split = cy + h * 0.0324;
			out.push(Shape::ellipse(
				[cx, cy],
				[w * 0.1835, h * 0.1392],
				accent,
			));
			out.push(Shape::rect(
				[cx, split + h * 0.06],
				[w * 0.41, h * 0.12],
				0.0,
				cut,
			));
			out.push(Shape::circle_cap(
				[cx, cy + h * 0.0294],
				h * 0.1098,
				cy + h * 0.0843,
				accent,
			));
		}
		CardKind::Number(_) => {}
		CardKind::Imposter => {
			let side_center_y = cy;
			let side_x = w * 0.16;
			let side_half = [w * 0.116, h * 0.082];
			let side_radius = w * 0.016;
			for direction in [-1.0f32, 1.0] {
				let side_center = [cx + direction * side_x, side_center_y];
				push_total_diamond(out, side_center, side_half, side_radius, accent);
			}
			let left_center = [cx - side_x, side_center_y];
			out.push(Shape::rect(
				[left_center[0] + w * 0.022, left_center[1]],
				[w * 0.105, w * 0.105],
				w * 0.008,
				cut,
			));
			let right_center = [cx + side_x, side_center_y];
			let right_cut = [
				[right_center[0] - w * 0.052, right_center[1]],
				[right_center[0] + w * 0.052, right_center[1] - w * 0.05],
				[right_center[0] + w * 0.052, right_center[1] + w * 0.05],
			];
			push_solid_polygon(out, &right_cut, cut);
			let center_y = cy - h * 0.022;
			let center_half = [w * 0.165, h * 0.122];
			let center_radius = w * 0.022;
			let gap = w * 0.028;
			push_total_diamond(
				out,
				[cx, center_y],
				[center_half[0] + gap, center_half[1] + gap],
				center_radius,
				cut,
			);
			push_total_diamond(out, [cx, center_y], center_half, center_radius, accent);
			let kite = [
				[cx, center_y - h * 0.09],
				[cx + w * 0.07, center_y + h * 0.005],
				[cx, center_y + h * 0.075],
				[cx - w * 0.07, center_y + h * 0.005],
			];
			push_solid_polygon(out, &kite, cut);
			let inner = [
				[cx, center_y - h * 0.04],
				[cx + w * 0.03, center_y + h * 0.005],
				[cx, center_y + h * 0.04],
				[cx - w * 0.03, center_y + h * 0.005],
			];
			push_solid_polygon(out, &inner, accent);
		}
		CardKind::Sylop => {
			let ring = w * 0.263;
			out.push(Shape::circle(center, ring, accent));
			out.push(Shape::circle(center, ring * 0.94, cut));
			out.push(Shape::circle(center, ring * 0.75, accent));
			out.push(Shape::circle(center, ring * 0.656, cut));
			out.push(Shape::circle(center, ring * 0.568, accent));
			let kite_outer = [
				[cx, cy - h * 0.1863],
				[cx + w * 0.0782, cy],
				[cx, cy + h * 0.1863],
				[cx - w * 0.0782, cy],
			];
			push_solid_polygon(out, &kite_outer, cut);
			let kite_inner = [
				[cx, cy - h * 0.1765],
				[cx + w * 0.0662, cy],
				[cx, cy + h * 0.1765],
				[cx - w * 0.0662, cy],
			];
			push_solid_polygon(out, &kite_inner, accent);
			out.push(Shape::segment(
				[cx - w * 0.17, cy],
				[cx + w * 0.17, cy],
				(w * 0.019).max(1.0),
				cut,
			));
		}
	}
}

fn card_back_color(family: Option<Family>) -> Color {
	match family {
		Some(Family::Blood) => CARD_BACK_BLOOD,
		_ => CARD_BACK_SAND,
	}
}

fn draw_card_back(
	out: &mut Vec<Shape>,
	center: [f32; 2],
	w: f32,
	h: f32,
	half: [f32; 2],
	radius: f32,
	top_x: f32,
	family: Option<Family>,
	alpha: f32,
) {
	let back = card_back_color(family);
	draw_card_back_with_colors(out, center, w, h, half, radius, top_x, back, CARD_BACK_INK, alpha);
}

/// Empty-pile placeholder: ink field with the family color as border and linework.
pub fn draw_placeholder_card_back(
	out: &mut Vec<Shape>,
	center: [f32; 2],
	size: [f32; 2],
	family: Family,
	alpha: f32,
) {
	if alpha <= 0.01 {
		return;
	}
	let geometry = card_geometry(size);
	let w = geometry.half[0] * 2.0;
	let h = geometry.half[1] * 2.0;
	draw_card_back_with_colors(
		out,
		center,
		w,
		h,
		geometry.half,
		geometry.radius,
		geometry.top_x,
		CARD_BACK_INK,
		card_back_color(Some(family)),
		alpha,
	);
}

fn draw_card_back_with_colors(
	out: &mut Vec<Shape>,
	center: [f32; 2],
	w: f32,
	h: f32,
	half: [f32; 2],
	radius: f32,
	top_x: f32,
	field_base: Color,
	line_base: Color,
	alpha: f32,
) {
	let field = field_base.with_alpha(alpha);
	let line = line_base.with_alpha(alpha);
	push_rounded_hex(out, center, half, radius, top_x, line);
	let margin = half[1] * 0.0395;
	let inner_half = [(half[0] - margin).max(1.0), (half[1] - margin).max(1.0)];
	let inner_radius = (radius - margin).max(half[1] * 0.02);
	push_rounded_hex(out, center, inner_half, inner_radius, top_x, field);
	out.push(Shape::rect(center, [inner_half[0] * 2.0, h * 0.0432], 0.0, line));
	let inner_x = w * 0.1724;
	let outer_x = w * 0.2608;
	let inner_y = h * 0.326;
	let outer_y = h * 0.262;
	for direction in [-1.0f32, 1.0] {
		let bar = [
			[center[0] + direction * inner_x, center[1] - inner_y],
			[center[0] + direction * outer_x, center[1] - outer_y],
			[center[0] + direction * outer_x, center[1] + outer_y],
			[center[0] + direction * inner_x, center[1] + inner_y],
		];
		out.push(Shape::polygon(&bar, 0.0, line));
	}
	let slot_w = w * 0.0603;
	let slot_h = h * 0.262;
	out.push(Shape::rect(
		[center[0], center[1] - half[1] + slot_h * 0.5],
		[slot_w, slot_h],
		0.0,
		line,
	));
	out.push(Shape::rect(
		[center[0], center[1] + half[1] - slot_h * 0.5],
		[slot_w, slot_h],
		0.0,
		line,
	));
}

// ---- chips -----------------------------------------------------------------------

/// Draw a stack of chips rising upwards from `center`. Returns the top y of the stack.
pub fn draw_chip_stack(
	out: &mut Vec<Shape>,
	center: [f32; 2],
	count: u8,
	radius: f32,
	alpha: f32,
	color: Color,
) -> f32 {
	let shown = count.min(9);
	let step = radius * 0.42;
	for index in 0..shown {
		let y = center[1] - f32::from(index) * step;
		let c = [center[0], y];
		out.push(Shape::ellipse([
			c[0],
			y + radius * 0.16,
		], [radius, radius * 0.72], Color::rgba(0.0, 0.0, 0.0, 0.35 * alpha)));
		out.push(Shape::ellipse(c, [radius, radius * 0.78], color.with_alpha(alpha)));
		out.push(Shape::ellipse(c, [radius * 0.74, radius * 0.56], color.mix(WHITE, 0.25).with_alpha(alpha)));
		out.push(Shape::ellipse(c, [radius * 0.40, radius * 0.30], color.mix(INK, 0.30).with_alpha(alpha)));
	}
	center[1] - f32::from(shown.max(1) - 1) * step
}

// ---- dice ------------------------------------------------------------------------

pub fn draw_die(out: &mut Vec<Shape>, center: [f32; 2], size: f32, value: u8, alpha: f32) {
	let half = size * 0.5;
	out.push(Shape::rect([
		center[0],
		center[1] + size * 0.05,
	], [size, size], size * 0.18, Color::rgba(0.0, 0.0, 0.0, 0.4 * alpha)));
	out.push(Shape::rect(center, [size, size], size * 0.18, INK.with_alpha(alpha)));
	out.push(Shape::rect(center, [size * 0.90, size * 0.90], size * 0.15, CREAM.with_alpha(alpha)));
	let step = size * 0.24;
	let offsets: &[(f32, f32)] = match value {
		1 => &[(0.0, 0.0)],
		2 => &[(-1.0, -1.0), (1.0, 1.0)],
		3 => &[(-1.0, -1.0), (0.0, 0.0), (1.0, 1.0)],
		4 => &[(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)],
		5 => &[(-1.0, -1.0), (1.0, -1.0), (0.0, 0.0), (-1.0, 1.0), (1.0, 1.0)],
		_ => &[(-1.0, -1.0), (1.0, -1.0), (-1.0, 0.0), (1.0, 0.0), (-1.0, 1.0), (1.0, 1.0)],
	};
	for (dx, dy) in offsets {
		let pip = [center[0] + dx * step, center[1] + dy * step];
		if value == 1 {
			out.push(Shape::circle(pip, size * 0.115, BLOOD.with_alpha(alpha)));
		} else {
			out.push(Shape::circle(pip, size * 0.075, INK.with_alpha(alpha)));
		}
	}
	let _ = half;
}

// ---- token badges ----------------------------------------------------------------

/// Circular token badge with abbreviation text. Returns the label so callers can draw it.
pub fn draw_token_badge(
	out: &mut Vec<Shape>,
	texts: &mut Vec<SceneText>,
	center: [f32; 2],
	radius: f32,
	token: ShiftToken,
	alpha: f32,
	font_px: f32,
) {
	out.push(Shape::circle([
		center[0],
		center[1] + radius * 0.10,
	], radius, Color::rgba(0.0, 0.0, 0.0, 0.4 * alpha)));
	out.push(Shape::circle(center, radius, GOLD.with_alpha(0.95 * alpha)));
	out.push(Shape::circle(center, radius * 0.82, Color::rgb(0.16, 0.12, 0.09).with_alpha(alpha)));
	out.push(Shape::circle(center, radius * 0.82, GOLD_DIM.with_alpha(0.5 * alpha)));
	out.push(Shape::circle(center, radius * 0.74, Color::rgb(0.10, 0.08, 0.07).with_alpha(alpha)));
	texts.push(SceneText {
		pos: [center[0], center[1]],
		text: token_abbrev(token).to_string(),
		size: font_px.max(7.0),
		color: c32(GOLD.with_alpha(alpha)),
		align: Align2::CENTER_CENTER,
	});
}

/// Circular spent-token badge drawn in muted grey colours.
pub fn draw_token_badge_dimmed(
	out: &mut Vec<Shape>,
	texts: &mut Vec<SceneText>,
	center: [f32; 2],
	radius: f32,
	token: ShiftToken,
	alpha: f32,
	font_px: f32,
) {
	let rim = Color::rgb(0.44, 0.46, 0.50);
	let face = Color::rgb(0.17, 0.18, 0.21);
	let accent = Color::rgb(0.35, 0.37, 0.41);
	let bg = Color::rgb(0.10, 0.11, 0.13);
	out.push(Shape::circle([
		center[0],
		center[1] + radius * 0.10,
	], radius, Color::rgba(0.0, 0.0, 0.0, 0.4 * alpha)));
	out.push(Shape::circle(center, radius, rim.with_alpha(0.85 * alpha)));
	out.push(Shape::circle(center, radius * 0.82, face.with_alpha(alpha)));
	out.push(Shape::circle(center, radius * 0.82, accent.with_alpha(0.30 * alpha)));
	out.push(Shape::circle(center, radius * 0.74, bg.with_alpha(alpha)));
	texts.push(SceneText {
		pos: [center[0], center[1]],
		text: token_abbrev(token).to_string(),
		size: font_px.max(7.0),
		color: c32(accent.with_alpha(alpha)),
		align: Align2::CENTER_CENTER,
	});
}

#[cfg(test)]
mod tests {
	use super::*;

	fn shape_color(shape: &Shape) -> Color {
		match shape {
			Shape::RoundRect { color, .. }
			| Shape::Ellipse { color, .. }
			| Shape::Segment { color, .. }
			| Shape::Polygon { color, .. }
			| Shape::CircleCap { color, .. } => *color,
		}
	}

	fn assert_placeholder_colors(family: Family, line: Color) {
		let mut shapes = Vec::new();
		draw_placeholder_card_back(&mut shapes, [50.0, 60.0], [40.0, 58.5], family, 1.0);
		assert_eq!(shapes.len(), 7);
		let colors: Vec<Color> = shapes.iter().map(shape_color).collect();
		assert_eq!(colors[0], line);
		assert_eq!(colors[1], CARD_BACK_INK);
		assert!(colors[2..].iter().all(|color| *color == line));
	}

	#[test]
	fn placeholder_card_back_uses_ink_field_and_family_linework() {
		assert_placeholder_colors(Family::Sand, CARD_BACK_SAND);
		assert_placeholder_colors(Family::Blood, CARD_BACK_BLOOD);
	}
}
