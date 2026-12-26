use kessel_render::Shape;

use crate::art::GOLD;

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

/// Draws the single shared outline glow behind an object.
pub fn draw(
	shapes: &mut Vec<Shape>,
	center: [f32; 2],
	size: [f32; 2],
	radius: f32,
	strength: f32,
	pulse: f32,
	scale: f32,
) {
	if strength <= 0.001 {
		return;
	}
	let pad = OUTLINE_PAD * scale * strength;
	let alpha = ((OUTLINE_BASE_ALPHA + OUTLINE_PULSE_ALPHA * pulse) * strength).clamp(0.0, 0.95);
	shapes.push(Shape::rect(
		center,
		[size[0] + pad, size[1] + pad],
		radius + pad * 0.5,
		GOLD.with_alpha(alpha),
	));
}
