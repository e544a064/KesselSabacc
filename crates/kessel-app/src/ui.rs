use egui::Align2;
use egui::Context;
use egui::RichText;
use egui::ScrollArea;
use egui::Ui;

const MODAL_WINDOW_CHROME: f32 = 92.0;

/// Logical-points distances from each screen edge that must stay clear of system UI.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
	pub left: f32,
	pub top: f32,
	pub right: f32,
	pub bottom: f32,
}

impl Insets {
}

/// Everything shared UI code needs to know about the current surface and input mode.
#[derive(Clone, Copy, Debug)]
pub struct Viewport {
	pub size: [f32; 2],
	pub insets: Insets,
	pub touch: bool,
}

impl Viewport {
	pub fn new(size: [f32; 2], insets: Insets, touch: bool) -> Viewport {
		Viewport { size: [size[0].max(1.0), size[1].max(1.0)], insets, touch }
	}

	pub fn content_size(&self) -> [f32; 2] {
		[
			(self.size[0] - self.insets.left - self.insets.right).max(1.0),
			(self.size[1] - self.insets.top - self.insets.bottom).max(1.0),
		]
	}

	/// Offset from the full surface centre to the safe content centre.
	pub fn content_center_offset(&self) -> [f32; 2] {
		[
			(self.insets.left - self.insets.right) * 0.5,
			(self.insets.top - self.insets.bottom) * 0.5,
		]
	}

	pub fn content_rect(&self) -> egui::Rect {
		let [w, h] = self.content_size();
		let [ox, oy] = self.content_center_offset();
		let min = egui::pos2(self.size[0] * 0.5 + ox - w * 0.5, self.size[1] * 0.5 + oy - h * 0.5);
		egui::Rect::from_min_size(min, egui::vec2(w, h))
	}


	/// Fits a preferred control width inside the safe content area with a margin on each side.
	pub fn fit_width(&self, preferred: f32, margin: f32) -> f32 {
		let available = (self.content_size()[0] - margin * 2.0).max(120.0);
		preferred.min(available)
	}

	pub fn touch_height(&self, base: f32) -> f32 {
		if self.touch {
			base.max(44.0)
		} else {
			base
		}
	}

	pub fn button_height(&self, font: f32) -> f32 {
		self.touch_height((font * 2.4).max(30.0))
	}
}

/// A standard centered modal: scrollable body, fixed footer, constrained to safe content.
pub fn modal_window(
	ctx: &Context,
	viewport: Viewport,
	title: impl Into<String>,
	preferred_width: f32,
	footer_height: f32,
	add_body: impl FnOnce(&mut Ui, f32),
	add_footer: impl FnOnce(&mut Ui),
) {
	let width = viewport.fit_width(preferred_width, 14.0);
	let content_height = viewport.content_size()[1];
	let available_height = (content_height - 20.0).max(140.0);
	let body_height = (available_height - MODAL_WINDOW_CHROME - footer_height).max(64.0);
	let [offset_x, offset_y] = viewport.content_center_offset();
	egui::Window::new(title.into())
	. collapsible(false)
	. resizable(false)
	. anchor(Align2::CENTER_CENTER, [offset_x, offset_y])
	. max_height(available_height)
	. constrain_to(viewport.content_rect())
	. show(ctx, |ui| {
		ui.set_width(width);
		add_body(ui, body_height);
		ui.add_space(6.0);
		add_footer(ui);
	});
}

/// Slide-fade motion applied to an animated modal or sheet.
#[derive(Clone, Copy, Debug)]
pub struct WindowMotion {
	pub alpha: f32,
	pub offset_y: f32,
	pub interactive: bool,
}

impl Default for WindowMotion {
	fn default() -> WindowMotion {
		WindowMotion { alpha: 1.0, offset_y: 0.0, interactive: true }
	}
}

/// Centered modal with an explicit slide-fade transform for predictive-back animations.
pub fn animated_modal_window(
	ctx: &Context,
	viewport: Viewport,
	area_id: egui::Id,
	title: impl Into<String>,
	preferred_width: f32,
	footer_height: f32,
	motion: WindowMotion,
	add_body: impl FnOnce(&mut Ui, f32),
	add_footer: impl FnOnce(&mut Ui),
) {
	let [offset_x, offset_y] = viewport.content_center_offset();
	animated_window(
		ctx,
		viewport,
		area_id,
		title.into(),
		preferred_width,
		footer_height,
		Align2::CENTER_CENTER,
		[offset_x, offset_y],
		motion,
		add_body,
		add_footer,
	);
}

/// Bottom-left sheet with an explicit slide-fade transform for predictive-back animations.
pub fn animated_sheet_window(
	ctx: &Context,
	viewport: Viewport,
	area_id: egui::Id,
	title: impl Into<String>,
	preferred_width: f32,
	footer_height: f32,
	motion: WindowMotion,
	add_body: impl FnOnce(&mut Ui, f32),
	add_footer: impl FnOnce(&mut Ui),
) {
	let offset = [12.0 + viewport.insets.left, -12.0 - viewport.insets.bottom];
	animated_window(
		ctx,
		viewport,
		area_id,
		title.into(),
		preferred_width,
		footer_height,
		Align2::LEFT_BOTTOM,
		offset,
		motion,
		add_body,
		add_footer,
	);
}

fn animated_window(
	ctx: &Context,
	viewport: Viewport,
	area_id: egui::Id,
	title: String,
	preferred_width: f32,
	footer_height: f32,
	anchor: Align2,
	anchor_offset: [f32; 2],
	motion: WindowMotion,
	add_body: impl FnOnce(&mut Ui, f32),
	add_footer: impl FnOnce(&mut Ui),
) {
	let alpha = motion.alpha.clamp(0.0, 1.0);
	if alpha <= 0.001 {
		return;
	}
	let width = viewport.fit_width(preferred_width, 14.0);
	let content_height = viewport.content_size()[1];
	let available_height = (content_height - 20.0).max(140.0);
	let body_height = (available_height - MODAL_WINDOW_CHROME - footer_height).max(64.0);
	let style = ctx.global_style();
	let frame = egui::Frame::window(&style);
	egui::Area::new(area_id)
	. order(egui::Order::Middle)
	. anchor(anchor, [anchor_offset[0], anchor_offset[1] + motion.offset_y])
	. constrain(false)
	. movable(false)
	. interactable(motion.interactive)
	. show(ctx, |ui| {
		ui.multiply_opacity(alpha);
		frame.show(ui, |ui| {
			ui.set_width(width);
			ui.vertical(|ui| {
				ui.label(RichText::new(&title).size(16.0).strong());
				ui.separator();
				add_body(ui, body_height);
				ui.add_space(6.0);
				add_footer(ui);
			});
		});
	});
}

/// Vertically scrollable modal body that shrinks to its content until it hits the cap.
pub fn scroll_body(ui: &mut Ui, max_height: f32, add_contents: impl FnOnce(&mut Ui)) {
	ScrollArea::vertical()
	. max_height(max_height)
	. auto_shrink([false, true])
	. show(ui, |ui| {
		ui.set_width(ui.available_width());
		add_contents(ui);
	});
}

pub fn button(label: impl Into<String>, font: f32, viewport: Viewport) -> egui::Button<'static> {
	egui::Button::new(RichText::new(label.into()).size(font))
	. min_size(egui::vec2(0.0, viewport.button_height(font)))
}

pub fn choice_button(
	selected: bool,
	label: impl Into<String>,
	font: f32,
	viewport: Viewport,
) -> egui::Button<'static> {
	let side = viewport.touch_height((font * 1.9).max(28.0));
	egui::Button::selectable(selected, RichText::new(label.into()).size(font))
	. min_size(egui::vec2(side, side))
}

/// Stacks footer buttons when a row would overflow the available width.
pub fn footer_columns(count: usize, button_width: f32, available_width: f32, spacing: f32) -> usize {
	if count <= 1 {
		return 1;
	}
	let needed = count as f32 * button_width + (count - 1) as f32 * spacing;
	if needed <= available_width {
		count
	} else {
		1
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn content_size_and_center_follow_insets() {
		let viewport = Viewport::new(
			[800.0, 360.0],
			Insets { left: 32.0, top: 0.0, right: 48.0, bottom: 24.0 },
			true,
		);
		assert_eq!(viewport.content_size(), [720.0, 336.0]);
		assert_eq!(viewport.content_center_offset(), [-8.0, -12.0]);
		assert_eq!(viewport.content_rect().min, egui::pos2(32.0, 0.0));
		assert_eq!(viewport.content_rect().max, egui::pos2(752.0, 336.0));
	}

	#[test]
	fn fit_width_stays_inside_safe_content() {
		let viewport = Viewport::new(
			[640.0, 360.0],
			Insets { left: 24.0, top: 0.0, right: 24.0, bottom: 16.0 },
			true,
		);
		assert_eq!(viewport.fit_width(520.0, 12.0), 520.0);
		assert_eq!(viewport.fit_width(700.0, 12.0), 568.0);
		let narrow = Viewport::new([320.0, 640.0], Insets::default(), true);
		assert_eq!(narrow.fit_width(420.0, 12.0), 296.0);
	}

	#[test]
	fn touch_controls_keep_a_minimum_target_and_stack_when_narrow() {
		let touch = Viewport::new([640.0, 360.0], Insets::default(), true);
		let desktop = Viewport::new([640.0, 360.0], Insets::default(), false);
		assert_eq!(touch.button_height(12.0), 44.0);
		assert!(desktop.button_height(12.0) < 44.0);
		assert_eq!(footer_columns(2, 170.0, 420.0, 8.0), 2);
		assert_eq!(footer_columns(2, 170.0, 300.0, 8.0), 1);
	}
}
