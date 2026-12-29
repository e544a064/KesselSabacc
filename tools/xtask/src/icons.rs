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
const BLACK: [u8; 3] = [0, 0, 0];
/// Sylop glyph ratios derived from the in-game card symbol (`art.rs`), scaled so the
/// diamond's outer tips span the full symbol height.
const RING_RADIUS: f32 = 0.4830;
const RING_OUTER_INNER: f32 = 0.94;
const RING_INNER_OUTER: f32 = 0.75;
const RING_INNER_INNER: f32 = 0.656;
const CENTER_DISK: f32 = 0.568;
const KITE_OUTER_HALF_W: f32 = 0.1436;
const KITE_INNER_HALF_W: f32 = 0.1216;
const KITE_INNER_HALF_H: f32 = 0.4737;
const BAR_HALF_LEN: f32 = 0.3122;
const BAR_THICKNESS: f32 = 0.0349;
const ADAPTIVE_SYMBOL_HEIGHT: f32 = 72.0;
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

fn fill_circle(pixmap: &mut Pixmap, center: [f32; 2], radius: f32, color: [u8; 3]) {
	let mut builder = PathBuilder::new();
	builder.push_circle(center[0], center[1], radius);
	if let Some(path) = builder.finish() {
		let mut paint = Paint::default();
		paint.set_color_rgba8(color[0], color[1], color[2], 255);
		paint.anti_alias = true;
		pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
	}
}

fn fill_polygon(pixmap: &mut Pixmap, points: &[[f32; 2]], color: [u8; 3]) {
	let mut builder = PathBuilder::new();
	for (index, point) in points.iter().enumerate() {
		if index == 0 {
			builder.move_to(point[0], point[1]);
		} else {
			builder.line_to(point[0], point[1]);
		}
	}
	builder.close();
	if let Some(path) = builder.finish() {
		let mut paint = Paint::default();
		paint.set_color_rgba8(color[0], color[1], color[2], 255);
		paint.anti_alias = true;
		pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
	}
}

fn fill_rect(pixmap: &mut Pixmap, rect: [f32; 4], color: [u8; 3]) {
	let mut builder = PathBuilder::new();
	if let Some(rect) = tiny_skia::Rect::from_xywh(rect[0], rect[1], rect[2], rect[3]) {
		builder.push_rect(rect);
	}
	if let Some(path) = builder.finish() {
		let mut paint = Paint::default();
		paint.set_color_rgba8(color[0], color[1], color[2], 255);
		paint.anti_alias = true;
		pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
	}
}

fn kite_points(center: [f32; 2], half_w: f32, half_h: f32) -> [[f32; 2]; 4] {
	[
		[center[0], center[1] - half_h],
		[center[0] + half_w, center[1]],
		[center[0], center[1] + half_h],
		[center[0] - half_w, center[1]],
	]
}

fn draw_sylop(pixmap: &mut Pixmap, center: [f32; 2], height: f32) {
	let radius = height * RING_RADIUS;
	fill_circle(pixmap, center, radius, SAND);
	fill_circle(pixmap, center, radius * RING_OUTER_INNER, BLACK);
	fill_circle(pixmap, center, radius * RING_INNER_OUTER, SAND);
	fill_circle(pixmap, center, radius * RING_INNER_INNER, BLACK);
	fill_circle(pixmap, center, radius * CENTER_DISK, SAND);
	let kite_outer = kite_points(center, height * KITE_OUTER_HALF_W, height * 0.5);
	fill_polygon(pixmap, &kite_outer, BLACK);
	let kite_inner = kite_points(
		center,
		height * KITE_INNER_HALF_W,
		height * KITE_INNER_HALF_H,
	);
	fill_polygon(pixmap, &kite_inner, SAND);
	let bar_width = height * BAR_HALF_LEN * 2.0;
	let bar_height = height * BAR_THICKNESS;
	fill_rect(
		pixmap,
		[
			center[0] - bar_width * 0.5,
			center[1] - bar_height * 0.5,
			bar_width,
			bar_height,
		],
		BLACK,
	);
}

fn fill_canvas_black(pixmap: &mut Pixmap) {
	let width = pixmap.width() as f32;
	let height = pixmap.height() as f32;
	fill_rect(pixmap, [0.0, 0.0, width, height], BLACK);
}

fn render_desktop_icon(size: u32) -> Result<Pixmap> {
	let mut pixmap = Pixmap::new(size, size).context("allocate desktop icon")?;
	let side = size as f32;
	let center = [side * 0.5, side * 0.5];
	fill_circle(&mut pixmap, center, side * 0.5, BLACK);
	draw_sylop(&mut pixmap, center, side);
	Ok(pixmap)
}

#[derive(Clone, Copy)]
enum LegacyMask {
	RoundedSquare,
	Circle,
}

fn legacy_mask_contains(mask: LegacyMask, nx: f32, ny: f32) -> bool {
	match mask {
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
	}
}

fn apply_legacy_mask(pixmap: &mut Pixmap, mask: LegacyMask) {
	const SAMPLES: u32 = 4;
	let width = pixmap.width();
	let height = pixmap.height();
	let data = pixmap.data_mut();
	for y in 0..height {
		for x in 0..width {
			let mut inside = 0u32;
			for sample_y in 0..SAMPLES {
				for sample_x in 0..SAMPLES {
					let px = x as f32 + (sample_x as f32 + 0.5) / SAMPLES as f32;
					let py = y as f32 + (sample_y as f32 + 0.5) / SAMPLES as f32;
					let nx = px / width as f32 * 2.0 - 1.0;
					let ny = py / height as f32 * 2.0 - 1.0;
					if legacy_mask_contains(mask, nx, ny) {
						inside += 1;
					}
				}
			}
			let total = SAMPLES * SAMPLES;
			if inside < total {
				let index = ((y * width + x) * 4) as usize;
				if inside == 0 {
					data[index..index + 4].fill(0);
				} else {
					for channel in &mut data[index..index + 4] {
						*channel = ((*channel as u32 * inside + total / 2) / total) as u8;
					}
				}
			}
		}
	}
}

fn render_legacy_icon(size: u32, mask: LegacyMask) -> Result<Pixmap> {
	let mut pixmap = Pixmap::new(size, size).context("allocate legacy icon")?;
	fill_canvas_black(&mut pixmap);
	let side = size as f32;
	draw_sylop(&mut pixmap, [side * 0.5, side * 0.5], side);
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

struct SylopPaths {
	sand: Vec<String>,
	cut: Vec<String>,
	monochrome: String,
}

fn sylop_paths(height: f32) -> SylopPaths {
	let radius = height * RING_RADIUS;
	let circle = |scale: f32| circle_path_data(0.0, 0.0, radius * scale);
	let kite_outer = kite_points([0.0, 0.0], height * KITE_OUTER_HALF_W, height * 0.5);
	let kite_inner = kite_points(
		[0.0, 0.0],
		height * KITE_INNER_HALF_W,
		height * KITE_INNER_HALF_H,
	);
	let bar_width = height * BAR_HALF_LEN * 2.0;
	let bar_height = height * BAR_THICKNESS;
	let bar = [
		-bar_width * 0.5,
		-bar_height * 0.5,
		bar_width,
		bar_height,
	];
	let sand = vec![
		circle(1.0),
		circle(RING_INNER_OUTER),
		circle(CENTER_DISK),
		polygon_path_data(&kite_inner),
	];
	let cut = vec![
		circle(RING_OUTER_INNER),
		circle(RING_INNER_INNER),
		polygon_path_data(&kite_outer),
		rect_path_data(bar),
	];
	let monochrome_ring = |outer: f32, inner: f32| {
		format!(
			"{}{}",
			circle_path_data(0.0, 0.0, radius * outer),
			circle_path_data(0.0, 0.0, radius * inner),
		)
	};
	let monochrome = format!(
		"{}{}{}",
		monochrome_ring(1.0, RING_OUTER_INNER),
		monochrome_ring(RING_INNER_OUTER, RING_INNER_INNER),
		polygon_path_data(&kite_outer),
	);
	SylopPaths { sand, cut, monochrome }
}

fn android_background_xml() -> String {
	"<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<vector xmlns:android=\"http://schemas.android.com/apk/res/android\"\n\tandroid:width=\"108dp\"\n\tandroid:height=\"108dp\"\n\tandroid:viewportWidth=\"108\"\n\tandroid:viewportHeight=\"108\">\n\n\t<path\n\t\tandroid:fillColor=\"#000000\"\n\t\tandroid:pathData=\"M0,0h108v108h-108z\" />\n</vector>\n".to_string()
}

fn android_foreground_xml() -> String {
	let paths = sylop_paths(ADAPTIVE_SYMBOL_HEIGHT);
	let mut xml = String::new();
	xml.push_str(
		"<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<vector xmlns:android=\"http://schemas.android.com/apk/res/android\"\n\tandroid:width=\"108dp\"\n\tandroid:height=\"108dp\"\n\tandroid:viewportWidth=\"108\"\n\tandroid:viewportHeight=\"108\">\n\n\t<group android:translateX=\"54\" android:translateY=\"54\">\n",
	);
	let mut add_path = |color: &str, data: &str| {
		xml.push_str(&format!(
			"\t\t<path\n\t\t\tandroid:fillColor=\"{color}\"\n\t\t\tandroid:pathData=\"{data}\" />\n",
		));
	};
	add_path("#DD9D43", &paths.sand[0]);
	add_path("#000000", &paths.cut[0]);
	add_path("#DD9D43", &paths.sand[1]);
	add_path("#000000", &paths.cut[1]);
	add_path("#DD9D43", &paths.sand[2]);
	add_path("#000000", &paths.cut[2]);
	add_path("#DD9D43", &paths.sand[3]);
	add_path("#000000", &paths.cut[3]);
	xml.push_str("\t</group>\n</vector>\n");
	xml
}

fn android_monochrome_xml() -> String {
	let paths = sylop_paths(ADAPTIVE_SYMBOL_HEIGHT);
	format!(
		"<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<vector xmlns:android=\"http://schemas.android.com/apk/res/android\"\n\tandroid:width=\"108dp\"\n\tandroid:height=\"108dp\"\n\tandroid:viewportWidth=\"108\"\n\tandroid:viewportHeight=\"108\">\n\n\t<group android:translateX=\"54\" android:translateY=\"54\">\n\t\t<path\n\t\t\tandroid:fillColor=\"#FFFFFF\"\n\t\t\tandroid:fillType=\"evenOdd\"\n\t\t\tandroid:pathData=\"{}\" />\n\t</group>\n</vector>\n",
		paths.monochrome,
	)
}

fn adaptive_icon_xml() -> String {
	"<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<adaptive-icon xmlns:android=\"http://schemas.android.com/apk/res/android\">\n\t<background android:drawable=\"@drawable/ic_launcher_background\" />\n\t<foreground android:drawable=\"@drawable/ic_launcher_foreground\" />\n\t<monochrome android:drawable=\"@drawable/ic_launcher_monochrome\" />\n</adaptive-icon>\n".to_string()
}

fn icon_bytes_match(path: &Path, existing: &[u8], expected: &[u8]) -> bool {
	if path.extension().and_then(|extension| extension.to_str()) == Some("xml") {
		let normalize = |bytes: &[u8]| -> Vec<u8> {
			bytes.iter().copied().filter(|byte| *byte != b'\r').collect()
		};
		normalize(existing) == normalize(expected)
	} else {
		existing == expected
	}
}

pub fn generate_icons(root: &Path, check: bool) -> Result<usize> {
	let mut files: BTreeMap<PathBuf, Vec<u8>> = BTreeMap::new();
	let desktop = root.join("assets").join("icons").join("desktop");
	for &size in DESKTOP_PNG_SIZES {
		let pixmap = render_desktop_icon(size)?;
		files.insert(desktop.join(format!("icon-{size}.png")), encode_png(&pixmap)?);
	}
	files.insert(desktop.join("kessel-sabacc.ico"), encode_ico()?);
	files.insert(desktop.join("kessel-sabacc.icns"), encode_icns()?);

	let android = (
		root
		. join("android")
		. join("app")
		. join("src")
		. join("main")
		. join("res")
	);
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
			match fs::read(path) {
				Ok(existing) if icon_bytes_match(path, &existing, bytes) => {}
				_ => mismatches.push(path.clone()),
			}
		} else {
			if let Some(parent) = path.parent() {
				fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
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

#[cfg(test)]
mod tests {
	use super::*;

	fn pixel(pixmap: &Pixmap, x: u32, y: u32) -> [u8; 4] {
		let index = ((y * pixmap.width() + x) * 4) as usize;
		pixmap.data()[index..index + 4].try_into().unwrap()
	}

	#[test]
	fn adaptive_symbol_fits_visible_viewport_with_edge_tips() {
		let center = 54.0;
		let half = ADAPTIVE_SYMBOL_HEIGHT * 0.5;
		assert!((center - half - 18.0).abs() < 0.001);
		assert!((center + half - 90.0).abs() < 0.001);
		assert!(ADAPTIVE_SYMBOL_HEIGHT * RING_RADIUS < half);
	}

	#[test]
	fn desktop_icon_has_black_background_and_sand_sylop() {
		let pixmap = render_desktop_icon(128).unwrap();
		assert_eq!(pixel(&pixmap, 0, 0), [0, 0, 0, 0]);
		assert_eq!(pixel(&pixmap, 127, 0), [0, 0, 0, 0]);
		assert_eq!(pixel(&pixmap, 0, 127), [0, 0, 0, 0]);
		assert_eq!(pixel(&pixmap, 127, 127), [0, 0, 0, 0]);
		let center = 64;
		assert!(pixel(&pixmap, center, 0)[3] > 200);
		assert!(pixel(&pixmap, 0, center)[3] > 200);
		let sand = [SAND[0], SAND[1], SAND[2], 255];
		assert_eq!(pixel(&pixmap, center, center), [0, 0, 0, 255]);
		assert_eq!(pixel(&pixmap, center, center - 52), sand);
		assert_eq!(pixel(&pixmap, center + 60, center), sand);
	}

	#[test]
	fn xml_icon_check_ignores_crlf_line_endings_but_binary_stays_exact() {
		let lf = b"<vector>\n\t<path />\n</vector>\n";
		let crlf = b"<vector>\r\n\t<path />\r\n</vector>\r\n";
		let xml_path = Path::new("ic_launcher_foreground.xml");
		assert!(icon_bytes_match(xml_path, crlf, lf));
		assert!(!icon_bytes_match(xml_path, b"<vector>\r\n</vector>\r\n", lf));
		let png_path = Path::new("ic_launcher.png");
		assert!(!icon_bytes_match(png_path, b"a\r\nb", b"a\nb"));
	}

	#[test]
	fn legacy_masks_preserve_opaque_interior_and_clear_corners() {
		let round = render_legacy_icon(48, LegacyMask::Circle).unwrap();
		assert_eq!(pixel(&round, 0, 0)[3], 0);
		assert_eq!(pixel(&round, 23, 23)[3], 255);
		let square = render_legacy_icon(48, LegacyMask::RoundedSquare).unwrap();
		assert_eq!(pixel(&square, 0, 0)[3], 0);
		assert_eq!(pixel(&square, 23, 23)[3], 255);
	}
}
