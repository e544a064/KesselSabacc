use kessel_render::Shape;

use crate::art::GOLD;
use crate::art::card_geometry;
use crate::art::push_card_silhouette;

pub const OUTLINE_SECONDS: f32 = 0.28;
const OUTLINE_PAD: f32 = 6.0;
const OUTLINE_BASE_ALPHA: f32 = 0.35;
const OUTLINE_PULSE_ALPHA: f32 = 0.35;

#[derive(Clone, Copy, Default)]
pub struct Outline {
	progress: f32,
}

impl Outline {
	pub fn animate(&mut self, target: bool, dt: f32) {
		let goal = if target { 1.0 } else { 0.0 };
		let step = dt / OUTLINE_SECONDS;
		self.progress = advance_toward(self.progress, goal, step);
	}

	pub fn strength(&self) -> f32 {
		smoothstep(self.progress)
	}
}

pub fn smoothstep(progress: f32) -> f32 {
	let clamped = progress.clamp(0.0, 1.0);
	clamped * clamped * (3.0 - 2.0 * clamped)
}

fn advance_toward(current: f32, target: f32, step: f32) -> f32 {
	if current < target {
		(current + step).min(target)
	} else if current > target {
		(current - step).max(target)
	} else {
		current
	}
}

fn halo(strength: f32, pulse: f32, scale: f32) -> Option<(f32, kessel_render::Color)> {
	if strength <= 0.001 {
		return None;
	}
	let pad = OUTLINE_PAD * scale * strength;
	let alpha = ((OUTLINE_BASE_ALPHA + OUTLINE_PULSE_ALPHA * pulse) * strength).clamp(0.0, 0.95);
	Some((pad, GOLD.with_alpha(alpha)))
}

/// Draws the shared outline halo behind a rounded-rectangle object.
pub fn draw_rounded(
	shapes: &mut Vec<Shape>,
	center: [f32; 2],
	size: [f32; 2],
	radius: f32,
	strength: f32,
	pulse: f32,
	scale: f32,
) {
	let Some((pad, color)) = halo(strength, pulse, scale) else {
		return;
	};
	shapes.push(Shape::rect(
		center,
		[size[0] + pad, size[1] + pad],
		radius + pad * 0.5,
		color,
	));
}

/// Draws the shared outline halo behind a card, following its rounded-hex silhouette.
pub fn draw_card(
	shapes: &mut Vec<Shape>,
	center: [f32; 2],
	size: [f32; 2],
	strength: f32,
	pulse: f32,
	scale: f32,
) {
	let Some((pad, color)) = halo(strength, pulse, scale) else {
		return;
	};
	let geometry = card_geometry(size);
	push_card_silhouette(shapes, center, geometry, pad * 0.5, color);
}
