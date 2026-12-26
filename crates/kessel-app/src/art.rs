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

pub const BG_DARK: Color = Color::rgb(0.030, 0.035, 0.058);
pub const FELT: Color = Color::rgb(0.045, 0.085, 0.095);
pub const FELT_LIGHT: Color = Color::rgb(0.075, 0.135, 0.135);
pub const PANEL: Color = Color::rgba(0.085, 0.105, 0.15, 0.86);
pub const GOLD: Color = Color::rgb(0.90, 0.71, 0.34);
pub const GOLD_SOFT: Color = Color::rgba(0.90, 0.71, 0.34, 0.55);
pub const GOLD_DIM: Color = Color::rgb(0.45, 0.36, 0.20);
pub const CREAM: Color = Color::rgb(0.94, 0.90, 0.80);
pub const PAPER: Color = Color::rgb(0.92, 0.88, 0.79);
pub const PAPER_SHADE: Color = Color::rgb(0.82, 0.77, 0.66);
pub const INK: Color = Color::rgb(0.11, 0.10, 0.09);
pub const SAND: Color = Color::rgb(0.93, 0.66, 0.24);
pub const SAND_DARK: Color = Color::rgb(0.45, 0.29, 0.09);
pub const BLOOD: Color = Color::rgb(0.80, 0.17, 0.20);
pub const BLOOD_DARK: Color = Color::rgb(0.38, 0.06, 0.09);
pub const CARD_BACK: Color = Color::rgb(0.065, 0.085, 0.155);
pub const DANGER: Color = Color::rgb(0.95, 0.38, 0.32);
pub const GOOD: Color = Color::rgb(0.46, 0.84, 0.58);
pub const TEXT_DIM: Color = Color::rgb(0.62, 0.66, 0.74);
pub const WHITE: Color = Color::rgb(0.96, 0.96, 0.96);

pub fn c32(color: Color) -> Color32 {
	Color32::from_rgba_unmultiplied(
		(color.r.clamp(0.0, 1.0) * 255.0) as u8,
		(color.g.clamp(0.0, 1.0) * 255.0) as u8,
		(color.b.clamp(0.0, 1.0) * 255.0) as u8,
		(color.a.clamp(0.0, 1.0) * 255.0) as u8,
	)
}

pub fn family_color(family: Family) -> Color {
	match family {
		Family::Sand => SAND,
		Family::Blood => BLOOD,
	}
}

pub fn family_dark(family: Family) -> Color {
	match family {
		Family::Sand => SAND_DARK,
		Family::Blood => BLOOD_DARK,
	}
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

fn seg(out: &mut Vec<Shape>, a: [f32; 2], b: [f32; 2], thickness: f32, color: Color) {
	out.push(Shape::segment(a, b, thickness, color));
}

/// Seven-segment numeral (1-9) drawn with capsule strokes.
fn draw_numeral(
	out: &mut Vec<Shape>,
	center: [f32; 2],
	w: f32,
	h: f32,
	thickness: f32,
	value: u8,
	color: Color,
) {
	let x0 = center[0] - w * 0.5;
	let x1 = center[0] + w * 0.5;
	let y0 = center[1] - h * 0.5;
	let ym = center[1];
	let y1 = center[1] + h * 0.5;
	let inset = thickness * 0.55;
	// segment order: a b c d e f g
	let active: [bool; 7] = match value {
		1 => [false, true, true, false, false, false, false],
		2 => [true, true, false, true, true, false, true],
		3 => [true, true, true, true, false, false, true],
		4 => [false, true, true, false, false, true, true],
		5 => [true, false, true, true, false, true, true],
		6 => [true, false, true, true, true, true, true],
		7 => [true, true, true, false, false, false, false],
		8 => [true, true, true, true, true, true, true],
		9 => [true, true, true, true, false, true, true],
		_ => [false; 7],
	};
	if active[0] {
		seg(out, [x0 + inset, y0], [x1 - inset, y0], thickness, color);
	}
	if active[1] {
		seg(out, [x1, y0 + inset], [x1, ym - inset], thickness, color);
	}
	if active[2] {
		seg(out, [x1, ym + inset], [x1, y1 - inset], thickness, color);
	}
	if active[3] {
		seg(out, [x0 + inset, y1], [x1 - inset, y1], thickness, color);
	}
	if active[4] {
		seg(out, [x0, ym + inset], [x0, y1 - inset], thickness, color);
	}
	if active[5] {
		seg(out, [x0, y0 + inset], [x0, ym - inset], thickness, color);
	}
	if active[6] {
		seg(out, [x0 + inset, ym], [x1 - inset, ym], thickness, color);
	}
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
) {
	if alpha <= 0.01 || squash.abs() <= 0.02 {
		return;
	}
	let w = size[0] * squash.abs();
	let h = size[1];
	let half = [w * 0.5, h * 0.5];
	// Drop shadow.
	out.push(Shape::rect([
		center[0],
		center[1] + h * 0.035,
	], [w * 0.98, h * 0.98], w * 0.085, Color::rgba(0.0, 0.0, 0.0, 0.45 * alpha)));

	let show_face = face_up && squash > 0.0 && face.is_some();
	if !show_face {
		// Face-down back. When the family is known (deck piles) the trim carries its colour.
		let accent = face.map(|card| family_color(card.family)).unwrap_or(GOLD);
		let base = if squash < 0.0 { CARD_BACK.mix(accent, 0.06) } else { CARD_BACK };
		out.push(Shape::rect(center, [w, h], w * 0.09, accent.mix(INK, 0.55).with_alpha(alpha)));
		out.push(Shape::rect(center, [w * 0.93, h * 0.95], w * 0.075, base.with_alpha(alpha)));
		// Trim line: a slightly smaller dark card over an accent card.
		out.push(Shape::rect(center, [w * 0.84, h * 0.88], w * 0.055, accent.with_alpha(0.8 * alpha)));
		out.push(Shape::rect(center, [w * 0.80, h * 0.85], w * 0.045, base.with_alpha(alpha)));
		// Center emblem.
		let cx = center[0];
		let cy = center[1];
		out.push(Shape::ellipse([cx, cy], [w * 0.20, w * 0.20], accent.with_alpha(0.8 * alpha)));
		out.push(Shape::ellipse([cx, cy], [w * 0.14, w * 0.14], base.with_alpha(alpha)));
		out.push(Shape::ellipse([cx, cy], [w * 0.06, w * 0.06], accent.with_alpha(0.9 * alpha)));
		for corner in [[-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]] {
			out.push(Shape::circle([
				cx + corner[0] * w * 0.30,
				cy + corner[1] * h * 0.36,
			], (w * 0.028).max(1.0), accent.with_alpha(0.65 * alpha)));
		}
		return;
	}
	let card = face.expect("face checked above");
	let accent = family_color(card.family);
	let accent_dark = family_dark(card.family);
	// Card body: accent edge with paper inset.
	out.push(Shape::rect(center, [w, h], w * 0.09, accent_dark.with_alpha(alpha)));
	out.push(Shape::rect(center, [w * 0.955, h * 0.965], w * 0.08, PAPER.with_alpha(alpha)));
	// Header band.
	let band_h = h * 0.19;
	let band_center = [center[0], center[1] - half[1] + h * 0.10];
	out.push(Shape::rect(band_center, [w * 0.88, band_h], w * 0.05, accent.with_alpha(alpha)));
	texts.push(SceneText {
		pos: [center[0], band_center[1]],
		text: family_name(card.family).to_string(),
		size: (h * 0.085).clamp(8.0, 16.0 * ui_scale),
		color: c32(accent_dark.with_alpha(alpha)),
		align: Align2::CENTER_CENTER,
	});
	// Central inset.
	let inner_center = [center[0], center[1] + h * 0.055];
	out.push(Shape::rect(inner_center, [
		w * 0.72,
		h * 0.56,
	], w * 0.045, PAPER_SHADE.with_alpha(0.55 * alpha)));
	let ink = INK.with_alpha(alpha);
	let cy = center[1] + h * 0.03;
	match card.kind {
		CardKind::Number(value) => {
			let glyph_w = w * 0.34;
			let glyph_h = h * 0.28;
			draw_numeral(out, [center[0], cy], glyph_w, glyph_h, (w * 0.062).max(2.0), value, ink);
		}
		CardKind::Imposter => {
			let dw = w * 0.24;
			let dh = h * 0.19;
			let c = [center[0], cy];
			let corners = [[c[0], c[1] - dh], [c[0] + dw, c[1]], [c[0], c[1] + dh], [c[0] - dw, c[1]]];
			for i in 0..4 {
				seg(out, corners[i], corners[(i + 1) % 4], (w * 0.04).max(1.5), ink);
			}
			// Masked face: two eyes.
			out.push(Shape::circle([c[0] - dw * 0.34, c[1] - dh * 0.08], w * 0.035, ink));
			out.push(Shape::circle([c[0] + dw * 0.34, c[1] - dh * 0.08], w * 0.035, ink));
			seg(out, [
				c[0] - dw * 0.30,
				c[1] + dh * 0.36,
			], [c[0] + dw * 0.30, c[1] + dh * 0.36], (w * 0.028).max(1.2), ink);
		}
		CardKind::Sylop => {
			let c = [center[0], cy];
			let outer = w * 0.15;
			out.push(Shape::circle(c, outer, ink));
			out.push(Shape::circle(c, outer * 0.68, PAPER_SHADE.with_alpha(0.85 * alpha)));
			out.push(Shape::circle(c, outer * 0.30, ink));
			// Orbiting dots, like a little system.
			out.push(Shape::circle([c[0] - outer * 1.45, c[1] - outer * 0.25], w * 0.026, ink));
			out.push(Shape::circle([c[0] + outer * 1.45, c[1] + outer * 0.25], w * 0.026, ink));
		}
	}
	if !matches!(card.kind, CardKind::Number(_)) {
		let label = match card.kind {
			CardKind::Imposter => "IMPOSTER",
			CardKind::Sylop => "SYLOP",
			CardKind::Number(_) => "",
		};
		texts.push(SceneText {
			pos: [center[0], center[1] + h * 0.365],
			text: label.to_string(),
			size: (h * 0.058).clamp(7.0, 11.0 * ui_scale),
			color: c32(accent_dark.with_alpha(alpha)),
			align: Align2::CENTER_CENTER,
		});
	}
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
