use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Context;
use anyhow::Result;
use tiny_skia::FillRule;
use tiny_skia::Paint;
use tiny_skia::PathBuilder;
use tiny_skia::Pixmap;
use tiny_skia::Transform;

const SAND: [u8; 3] = [0xDD, 0x9D, 0x43];
const INK: [u8; 3] = [0x21, 0x13, 0x10];
const CARD_ASPECT: f32 = 0.6843;
const CARD_TOP_RATIO: f32 = 0.411;
const ADAPTIVE_CARD_HEIGHT: f32 = 52.0;
const ANDROID_DENSITIES: &[(&str, u32)] = &[
	("mdpi", 48),
	("hdpi", 72),
	("xhdpi", 96),
	("xxhdpi", 144),
	("xxxhdpi", 192),
];
const DESKTOP_PNG_SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256, 512];
const ICO_SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256];
const ICNS_ENTRIES: &[(&[u8; 4], u32)] = &[
	(b"icp4", 16),
	(b"icp5", 32),
	(b"icp6", 64),
	(b"ic07", 128),
	(b"ic08", 256),
	(b"ic09", 512),
	(b"ic10", 1024),
];
const STARS: &[(f32, f32, f32, f32)] = &[
	(9.0, 13.0, 1.15, 0.95),
	(21.0, 8.0, 0.65, 0.55),
	(34.0, 17.0, 0.85, 0.75),
	(50.0, 7.0, 0.55, 0.50),
	(66.0, 14.0, 1.25, 0.90),
	(82.0, 8.0, 0.70, 0.65),
	(98.0, 17.0, 1.00, 0.85),
	(12.0, 31.0, 0.60, 0.50),
	(28.0, 38.0, 1.10, 0.85),
	(92.0, 34.0, 0.65, 0.60),
	(102.0, 46.0, 1.20, 0.90),
	(7.0, 52.0, 0.80, 0.60),
	(18.0, 69.0, 0.55, 0.50),
	(97.0, 66.0, 0.75, 0.65),
	(104.0, 80.0, 0.55, 0.45),
	(10.0, 88.0, 1.10, 0.85),
	(24.0, 101.0, 0.65, 0.55),
	(86.0, 97.0, 1.05, 0.85),
	(100.0, 101.0, 0.70, 0.60),
	(40.0, 106.0, 0.60, 0.50),
	(69.0, 108.0, 0.85, 0.70),
	(16.0, 43.0, 0.45, 0.40),
	(88.0, 48.0, 0.45, 0.40),
	(57.0, 101.0, 0.50, 0.45),
	(15.0, 100.0, 0.40, 0.35),
	(90.0, 87.0, 0.45, 0.40),
];

struct CardParts {
	outer: Vec<[f32; 2]>,
	inner: Vec<[f32; 2]>,
	outer_radius: f32,
	inner_radius: f32,
	band: [f32; 4],
	bars: Vec<Vec<[f32; 2]>>,
	slots: [[f32; 4]; 2],
}

fn card_parts(center: [f32; 2], height: f32) -> CardParts {
	let half_h = height * 0.5;
	let half_w = half_h * CARD_ASPECT;
	let outer_radius = height * 0.0441;
	let top_x = half_w * CARD_TOP_RATIO;
	let outer = vec![
		[center[0] - top_x, center[1] - half_h],
		[center[0] + top_x, center[1] - half_h],
		[center[0] + half_w, center[1]],
		[center[0] + top_x, center[1] + half_h],
		[center[0] - top_x, center[1] + half_h],
		[center[0] - half_w, center[1]],
	];
	let margin = height * 0.021;
	let inner_half_h = (half_h - margin).max(1.0);
	let inner_half_w = (half_w - margin).max(1.0);
	let inner_top_x = inner_half_w * CARD_TOP_RATIO;
	let inner = vec![
		[center[0] - inner_top_x, center[1] - inner_half_h],
		[center[0] + inner_top_x, center[1] - inner_half_h],
		[center[0] + inner_half_w, center[1]],
		[center[0] + inner_top_x, center[1] + inner_half_h],
		[center[0] - inner_top_x, center[1] + inner_half_h],
		[center[0] - inner_half_w, center[1]],
	];
	let inner_radius = (outer_radius - margin).max(height * 0.01);
	let band_height = height * 0.0432;
	let width = half_w * 2.0;
	let band = [
		center[0] - (half_w - margin),
		center[1] - band_height * 0.5,
		(half_w - margin) * 2.0,
		band_height,
	];
	let inner_x = width * 0.1724;
	let outer_x = width * 0.2608;
	let inner_y = height * 0.326;
	let outer_y = height * 0.262;
	let mut bars = Vec::new();
	for direction in [-1.0f32, 1.0] {
		bars.push(vec![
			[center[0] + direction * inner_x, center[1] - inner_y],
			[center[0] + direction * outer_x, center[1] - outer_y],
			[center[0] + direction * outer_x, center[1] + outer_y],
			[center[0] + direction * inner_x, center[1] + inner_y],
		]);
	}
	let slot_w = width * 0.0603;
	let slot_h = height * 0.262;
	let slots = [
		[center[0] - slot_w * 0.5, center[1] - half_h, slot_w, slot_h],
		[center[0] - slot_w * 0.5, center[1] + half_h - slot_h, slot_w, slot_h],
	];
	CardParts { outer, inner, outer_radius, inner_radius, band, bars, slots }
}

fn rounded_corners(points: &[[f32; 2]], radius: f32) -> Vec<([f32; 2], [f32; 2], [f32; 2])> {
	let count = points.len();
	let mut corners = Vec::with_capacity(count);
	for index in 0..count {
		let previous = points[(index + count - 1) % count];
		let current = points[index];
		let next = points[(index + 1) % count];
		let to_previous = [previous[0] - current[0], previous[1] - current[1]];
		let to_next = [next[0] - current[0], next[1] - current[1]];
		let len_previous = (to_previous[0] * to_previous[0] + to_previous[1] * to_previous[1]).sqrt();
		let len_next = (to_next[0] * to_next[0] + to_next[1] * to_next[1]).sqrt();
		let reach = radius.min(len_previous * 0.45).min(len_next * 0.45);
		let start = [
			current[0] + to_previous[0] / len_previous.max(0.001) * reach,
			current[1] + to_previous[1] / len_previous.max(0.001) * reach,
		];
		let end = [
			current[0] + to_next[0] / len_next.max(0.001) * reach,
			current[1] + to_next[1] / len_next.max(0.001) * reach,
		];
		corners.push((start, current, end));
	}
	corners
}

fn rounded_polygon_path(points: &[[f32; 2]], radius: f32) -> Option<tiny_skia::Path> {
	let corners = rounded_corners(points, radius);
	let mut builder = PathBuilder::new();
	for (index, (start, control, end)) in corners.iter().enumerate() {
		if index == 0 {
			builder.move_to(start[0], start[1]);
		} else {
			builder.line_to(start[0], start[1]);
		}
		builder.quad_to(control[0], control[1], end[0], end[1]);
	}
	builder.close();
	builder.finish()
}

fn polygon_path(points: &[[f32; 2]]) -> Option<tiny_skia::Path> {
	let mut builder = PathBuilder::new();
	for (index, point) in points.iter().enumerate() {
		if index == 0 {
			builder.move_to(point[0], point[1]);
		} else {
			builder.line_to(point[0], point[1]);
		}
	}
	builder.close();
	builder.finish()
}

fn fill_path(pixmap: &mut Pixmap, path: &tiny_skia::Path, color: [u8; 3], alpha: u8) {
	let mut paint = Paint::default();
	paint.set_color_rgba8(color[0], color[1], color[2], alpha);
	paint.anti_alias = true;
	pixmap.fill_path(path, &paint, FillRule::Winding, Transform::identity(), None);
}

fn fill_rounded_polygon(pixmap: &mut Pixmap, points: &[[f32; 2]], radius: f32, color: [u8; 3]) {
	if let Some(path) = rounded_polygon_path(points, radius) {
		fill_path(pixmap, &path, color, 255);
	}
}

fn fill_polygon(pixmap: &mut Pixmap, points: &[[f32; 2]], color: [u8; 3]) {
	if let Some(path) = polygon_path(points) {
		fill_path(pixmap, &path, color, 255);
	}
}

fn fill_rect(pixmap: &mut Pixmap, rect: [f32; 4], color: [u8; 3]) {
	let mut builder = PathBuilder::new();
	builder.push_rect(
		tiny_skia::Rect::from_xywh(rect[0], rect[1], rect[2], rect[3]).unwrap_or_else(|| {
			tiny_skia::Rect::from_xywh(0.0, 0.0, 1.0, 1.0).unwrap()
		}),
	);
	if let Some(path) = builder.finish() {
		fill_path(pixmap, &path, color, 255);
	}
}

fn draw_card_back(pixmap: &mut Pixmap, center: [f32; 2], height: f32) {
	let parts = card_parts(center, height);
	fill_rounded_polygon(pixmap, &parts.outer, parts.outer_radius, INK);
	fill_rounded_polygon(pixmap, &parts.inner, parts.inner_radius, SAND);
	fill_rect(pixmap, parts.band, INK);
	for bar in &parts.bars {
		fill_polygon(pixmap, bar, INK);
	}
	for slot in parts.slots {
		fill_rect(pixmap, slot, INK);
	}
}

fn draw_stars(pixmap: &mut Pixmap, size: f32) {
	let scale = size / 108.0;
	for &(x, y, radius, alpha) in STARS {
		let mut builder = PathBuilder::new();
		builder.push_circle(x * scale, y * scale, radius * scale);
		if let Some(path) = builder.finish() {
			fill_path(pixmap, &path, [255, 255, 255], (alpha * 255.0).round() as u8);
		}
	}
}

fn draw_background_and_card(pixmap: &mut Pixmap) {
	let width = pixmap.width() as f32;
	let height = pixmap.height() as f32;
	let size = width.max(height);
	let mut builder = PathBuilder::new();
	builder.push_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, width, height).unwrap());
	if let Some(path) = builder.finish() {
		fill_path(pixmap, &path, [0, 0, 0], 255);
	}
	draw_stars(pixmap, size);
	let card_height = ADAPTIVE_CARD_HEIGHT * size / 108.0;
	draw_card_back(pixmap, [width * 0.5, height * 0.5], card_height);
}

fn render_desktop_icon(size: u32) -> Result<Pixmap> {
	let mut pixmap = Pixmap::new(size, size).context("allocate desktop icon")?;
	let side = size as f32;
	draw_card_back(&mut pixmap, [side * 0.5, side * 0.5], side * 0.875);
	Ok(pixmap)
}



#[derive(Clone, Copy)]
enum LegacyMask {
	RoundedSquare,
	Circle,
}

fn apply_legacy_mask(pixmap: &mut Pixmap, mask: LegacyMask) {
	let width = pixmap.width();
	let height = pixmap.height();
	let data = pixmap.data_mut();
	for y in 0..height {
		for x in 0..width {
			let nx = (x as f32 + 0.5) / width as f32 * 2.0 - 1.0;
			let ny = (y as f32 + 0.5) / height as f32 * 2.0 - 1.0;
			let inside = match mask {
				LegacyMask::Circle => nx * nx + ny * ny <= 1.0,
				LegacyMask::RoundedSquare => {
					let corner = 0.22f32;
					let in_corner = nx.abs() > 1.0 - corner && ny.abs() > 1.0 - corner;
					if in_corner {
						let dx = nx.abs() - (1.0 - corner);
						let dy = ny.abs() - (1.0 - corner);
						dx * dx + dy * dy <= corner * corner
					} else {
						true
					}
				}
			};
			if !inside {
				let index = ((y * width + x) * 4) as usize;
				data[index..index + 4].fill(0);
			}
		}
	}
}

fn render_legacy_icon(size: u32, mask: LegacyMask) -> Result<Pixmap> {
	let mut pixmap = Pixmap::new(size, size).context("allocate legacy icon")?;
	draw_background_and_card(&mut pixmap);
	apply_legacy_mask(&mut pixmap, mask);
	Ok(pixmap)
}

fn encode_png(pixmap: &Pixmap) -> Result<Vec<u8>> {
	pixmap.encode_png().map_err(|error| anyhow::anyhow!("encode PNG: {error:?}"))
}

fn straight_rgba(pixmap: &Pixmap) -> Vec<u8> {
	let mut rgba = Vec::with_capacity(pixmap.data().len());
	for pixel in pixmap.pixels() {
		let color = pixel.demultiply();
		rgba.extend_from_slice(&[color.red(), color.green(), color.blue(), color.alpha()]);
	}
	rgba
}

fn encode_ico() -> Result<Vec<u8>> {
	let mut directory = ico::IconDir::new(ico::ResourceType::Icon);
	for &size in ICO_SIZES {
		let pixmap = render_desktop_icon(size)?;
		let image = ico::IconImage::from_rgba_data(size, size, straight_rgba(&pixmap));
		let entry = ico::IconDirEntry::encode_as_png(&image).context("encode ICO entry")?;
		directory.add_entry(entry);
	}
	let mut bytes = Vec::new();
	directory.write(&mut bytes).context("write ICO")?;
	Ok(bytes)
}

fn encode_icns() -> Result<Vec<u8>> {
	let mut body = Vec::new();
	for &(tag, size) in ICNS_ENTRIES {
		let pixmap = render_desktop_icon(size)?;
		let png = encode_png(&pixmap)?;
		let length = (png.len() as u32 + 8).to_be_bytes();
		body.extend_from_slice(tag);
		body.extend_from_slice(&length);
		body.extend_from_slice(&png);
	}
	let mut bytes = Vec::with_capacity(body.len() + 8);
	bytes.extend_from_slice(b"icns");
	bytes.extend_from_slice(&((body.len() as u32 + 8).to_be_bytes()));
	bytes.extend_from_slice(&body);
	Ok(bytes)
}

fn format_point(point: [f32; 2]) -> String {
	format!("{:.3},{:.3}", point[0], point[1])
}

fn rounded_polygon_path_data(points: &[[f32; 2]], radius: f32) -> String {
	let corners = rounded_corners(points, radius);
	let mut path = String::new();
	for (index, (start, control, end)) in corners.iter().enumerate() {
		if index == 0 {
			path.push_str(&format!("M{}", format_point(*start)));
		} else {
			path.push_str(&format!("L{}", format_point(*start)));
		}
		path.push_str(&format!(
			"Q{} {}",
			format_point(*control),
			format_point(*end),
		));
	}
	path.push('Z');
	path
}

fn polygon_path_data(points: &[[f32; 2]]) -> String {
	let mut path = String::new();
	for (index, point) in points.iter().enumerate() {
		if index == 0 {
			path.push_str(&format!("M{}", format_point(*point)));
		} else {
			path.push_str(&format!("L{}", format_point(*point)));
		}
	}
	path.push('Z');
	path
}

fn rect_path_data(rect: [f32; 4]) -> String {
	format!(
		"M{:.3},{:.3}h{:.3}v{:.3}h{:.3}Z",
		rect[0],
		rect[1],
		rect[2],
		rect[3],
		-rect[2],
	)
}

fn circle_path_data(x: f32, y: f32, radius: f32) -> String {
	format!(
		"M{:.3},{:.3}a{:.3},{:.3} 0 1,0 {:.3},0a{:.3},{:.3} 0 1,0 {:.3},0Z",
		x - radius,
		y,
		radius,
		radius,
		radius * 2.0,
		radius,
		radius,
		-radius * 2.0,
	)
}

fn android_background_xml() -> String {
	let mut xml = String::new();
	xml.push_str(
		"<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<vector xmlns:android=\"http://schemas.android.com/apk/res/android\"\n\tandroid:width=\"108dp\"\n\tandroid:height=\"108dp\"\n\tandroid:viewportWidth=\"108\"\n\tandroid:viewportHeight=\"108\">\n\n\t<path\n\t\tandroid:fillColor=\"#000000\"\n\t\tandroid:pathData=\"M0,0h108v108h-108z\" />\n",
	);
	for &(x, y, radius, alpha) in STARS {
		xml.push_str(&format!(
			"\t<path\n\t\tandroid:fillColor=\"#FFFFFF\"\n\t\tandroid:fillAlpha=\"{:.2}\"\n\t\tandroid:pathData=\"{}\" />\n",
			alpha,
			circle_path_data(x, y, radius),
		));
	}
	xml.push_str("</vector>\n");
	xml
}

fn android_foreground_xml() -> String {
	let parts = card_parts([0.0, 0.0], ADAPTIVE_CARD_HEIGHT);
	let mut xml = String::new();
	xml.push_str(
		"<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<vector xmlns:android=\"http://schemas.android.com/apk/res/android\"\n\tandroid:width=\"108dp\"\n\tandroid:height=\"108dp\"\n\tandroid:viewportWidth=\"108\"\n\tandroid:viewportHeight=\"108\">\n\n\t<group android:translateX=\"54\" android:translateY=\"54\">\n",
	);
	let mut path = |color: &str, data: String| {
		xml.push_str(&format!(
			"\t\t<path\n\t\t\tandroid:fillColor=\"{color}\"\n\t\t\tandroid:pathData=\"{data}\" />\n",
		));
	};
	path(
		"#211310",
		rounded_polygon_path_data(&parts.outer, parts.outer_radius),
	);
	path(
		"#DD9D43",
		rounded_polygon_path_data(&parts.inner, parts.inner_radius),
	);
	path("#211310", rect_path_data(parts.band));
	for bar in &parts.bars {
		path("#211310", polygon_path_data(bar));
	}
	for slot in parts.slots {
		path("#211310", rect_path_data(slot));
	}
	xml.push_str("\t</group>\n</vector>\n");
	xml
}

fn android_monochrome_xml() -> String {
	let parts = card_parts([0.0, 0.0], ADAPTIVE_CARD_HEIGHT);
	let mut data = rounded_polygon_path_data(&parts.outer, parts.outer_radius);
	data.push_str(&rect_path_data(parts.band));
	for bar in &parts.bars {
		data.push_str(&polygon_path_data(bar));
	}
	format!(
		"<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<vector xmlns:android=\"http://schemas.android.com/apk/res/android\"\n\tandroid:width=\"108dp\"\n\tandroid:height=\"108dp\"\n\tandroid:viewportWidth=\"108\"\n\tandroid:viewportHeight=\"108\">\n\n\t<group android:translateX=\"54\" android:translateY=\"54\">\n\t\t<path\n\t\t\tandroid:fillColor=\"#FFFFFF\"\n\t\t\tandroid:fillType=\"evenOdd\"\n\t\t\tandroid:pathData=\"{data}\" />\n\t</group>\n</vector>\n",
	)
}

fn adaptive_icon_xml() -> String {
	"<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<adaptive-icon xmlns:android=\"http://schemas.android.com/apk/res/android\">\n\t<background android:drawable=\"@drawable/ic_launcher_background\" />\n\t<foreground android:drawable=\"@drawable/ic_launcher_foreground\" />\n\t<monochrome android:drawable=\"@drawable/ic_launcher_monochrome\" />\n</adaptive-icon>\n".to_string()
}

pub fn generate_icons(root: &Path, check: bool) -> Result<usize> {
	let mut files: BTreeMap<PathBuf, Vec<u8>> = BTreeMap::new();
	let desktop = root.join("assets").join("icons").join("desktop");
	for &size in DESKTOP_PNG_SIZES {
		let pixmap = render_desktop_icon(size)?;
		files.insert(
			desktop.join(format!("icon-{size}.png")),
			encode_png(&pixmap)?,
		);
	}
	files.insert(desktop.join("kessel-sabacc.ico"), encode_ico()?);
	files.insert(desktop.join("kessel-sabacc.icns"), encode_icns()?);

	let android = root.join("android").join("app").join("src").join("main").join("res");
	files.insert(
		android.join("drawable").join("ic_launcher_background.xml"),
		android_background_xml().into_bytes(),
	);
	files.insert(
		android.join("drawable").join("ic_launcher_foreground.xml"),
		android_foreground_xml().into_bytes(),
	);
	files.insert(
		android.join("drawable").join("ic_launcher_monochrome.xml"),
		android_monochrome_xml().into_bytes(),
	);
	for name in ["ic_launcher.xml", "ic_launcher_round.xml"] {
		files.insert(
			android.join("mipmap-anydpi-v26").join(name),
			adaptive_icon_xml().into_bytes(),
		);
	}
	for &(density, size) in ANDROID_DENSITIES {
		let square = render_legacy_icon(size, LegacyMask::RoundedSquare)?;
		let round = render_legacy_icon(size, LegacyMask::Circle)?;
		files.insert(
			android.join(format!("mipmap-{density}")).join("ic_launcher.png"),
			encode_png(&square)?,
		);
		files.insert(
			android.join(format!("mipmap-{density}")).join("ic_launcher_round.png"),
			encode_png(&round)?,
		);
	}

	let mut mismatches = Vec::new();
	for (path, bytes) in &files {
		if check {
			let existing = fs::read(path).ok();
			if existing.as_deref() != Some(bytes.as_slice()) {
				mismatches.push(path.clone());
			}
		} else {
			if let Some(parent) = path.parent() {
				fs::create_dir_all(parent)
				. with_context(|| format!("create {}", parent.display()))?;
			}
			fs::write(path, bytes).with_context(|| format!("write {}", path.display()))?;
		}
	}
	if check && !mismatches.is_empty() {
		for path in &mismatches {
			eprintln!("icons: out of date: {}", path.display());
		}
		anyhow::bail!("{} icon file(s) need regeneration", mismatches.len());
	}
	Ok(files.len())
}
