use qrcode::Color;
use qrcode::EcLevel;
use qrcode::QrCode;

pub const QUIET_ZONE_MODULES: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrMatrix {
	size: usize,
	modules: Vec<bool>,
}

impl QrMatrix {
	pub fn encode(text: &str) -> Option<QrMatrix> {
		let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::L).ok()?;
		let code_width = code.width();
		let colors = code.to_colors();
		let size = code_width + QUIET_ZONE_MODULES * 2;
		let mut modules = vec![false; size * size];
		for y in 0..code_width {
			for x in 0..code_width {
				let dark = colors[y * code_width + x] == Color::Dark;
				modules[(y + QUIET_ZONE_MODULES) * size + x + QUIET_ZONE_MODULES] = dark;
			}
		}
		Some(QrMatrix { size, modules })
	}

	#[cfg(test)]
	pub fn size(&self) -> usize {
		self.size
	}

	#[cfg(test)]
	pub fn module(&self, x: usize, y: usize) -> bool {
		self.modules[y * self.size + x]
	}

	pub fn to_color_image(&self) -> egui::ColorImage {
		let mut rgba = Vec::with_capacity(self.modules.len() * 4);
		for &dark in &self.modules {
			let value = if dark { 0 } else { 255 };
			rgba.extend_from_slice(&[value, value, value, 255]);
		}
		egui::ColorImage::from_rgba_unmultiplied([self.size, self.size], &rgba)
	}

	pub fn to_png(&self, target_side: u32) -> Option<Vec<u8>> {
		let target = target_side.max(self.size as u32) as usize;
		let module_px = ((target + self.size - 1) / self.size).max(1);
		let side = self.size * module_px;
		let row_bytes = side * 4;
		let mut pixels = vec![255u8; row_bytes * side];
		for y in 0..self.size {
			for x in 0..self.size {
				if !self.modules[y * self.size + x] {
					continue;
				}
				for py in 0..module_px {
					let row_start = (y * module_px + py) * row_bytes + x * module_px * 4;
					for px in 0..module_px {
						let offset = row_start + px * 4;
						pixels[offset] = 0;
						pixels[offset + 1] = 0;
						pixels[offset + 2] = 0;
						pixels[offset + 3] = 255;
					}
				}
			}
		}
		let mut bytes = Vec::new();
		let mut encoder = png::Encoder::new(&mut bytes, side as u32, side as u32);
		encoder.set_color(png::ColorType::Rgba);
		encoder.set_depth(png::BitDepth::Eight);
		let mut writer = encoder.write_header().ok()?;
		writer.write_image_data(&pixels).ok()?;
		writer.finish().ok()?;
		Some(bytes)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	const SAMPLE_INVITE: &str =
		"kessel2:abcdefgh-ijklmnop-qrstuvwx-yzabcdef-ghijklmn-opqrstuv-wxyzabcdef";

	#[test]
	fn qr_matrix_has_white_quiet_zone_and_expected_size() {
		let matrix = QrMatrix::encode(SAMPLE_INVITE).expect("encode sample invite");
		assert!(matrix.size() > QUIET_ZONE_MODULES * 2);
		for index in 0..QUIET_ZONE_MODULES {
			for along in 0..matrix.size() {
				assert!(!matrix.module(along, index));
				assert!(!matrix.module(along, matrix.size() - 1 - index));
				assert!(!matrix.module(index, along));
				assert!(!matrix.module(matrix.size() - 1 - index, along));
			}
		}
	}

	#[test]
	fn qr_matrix_is_deterministic_and_rejects_oversized_input() {
		assert_eq!(QrMatrix::encode(SAMPLE_INVITE), QrMatrix::encode(SAMPLE_INVITE));
		let too_long = "x".repeat(4000);
		assert!(QrMatrix::encode(&too_long).is_none());
	}

	#[test]
	fn qr_png_is_valid_rgba_png() {
		let matrix = QrMatrix::encode(SAMPLE_INVITE).expect("encode sample invite");
		let png = matrix.to_png(512).expect("encode png");
		assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
		let decoder = png::Decoder::new(std::io::Cursor::new(&png));
		let reader = decoder.read_info().expect("png header");
		let info = reader.info();
		assert_eq!(info.color_type, png::ColorType::Rgba);
		assert_eq!(info.bit_depth, png::BitDepth::Eight);
		assert_eq!(info.width, info.height);
		assert!(info.width >= 512);
	}
}
