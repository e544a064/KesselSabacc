#![allow(unused_parens)]

//! Small source classifier: tells the style checker which physical lines are code,
//! comment-only, or inside multi-line literals/block comments, and measures display
//! widths with tabs counted as four columns.

use unicode_width::UnicodeWidthChar;

#[derive(Clone, Debug, Default)]
pub struct LineInfo {
	pub full_width: usize,
	pub starts_in_noncode: bool,
	pub has_code: bool,
	pub saw_comment: bool,
	/// Column where a trailing (or mid-line block) comment starts, so comments do not
	/// count towards the code width.
	pub trailing_comment_col: Option<usize>,
}

impl LineInfo {
	pub fn comment_only(&self) -> bool {
		!self.has_code && self.saw_comment
	}

	pub fn code_width(&self) -> usize {
		self.trailing_comment_col.unwrap_or(self.full_width)
	}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
	Normal,
	String,
	RawString(usize),
	BlockComment(usize),
}

fn noncode(state: State) -> bool {
	matches!(state, State::String | State::RawString(_) | State::BlockComment(_))
}

fn add_width(info: &mut LineInfo, ch: char) {
	let w = if ch == '\t' {
		4
	} else {
		UnicodeWidthChar::width(ch).unwrap_or(0)
	};
	info.full_width += w;
}

/// Character literal length starting at `start` (which must be a single quote), if it is a
/// char literal rather than a lifetime. Returns the index of the closing quote.
fn char_literal_end(chars: &[char], start: usize) -> Option<usize> {
	let next = *chars.get(start + 1)?;
	if next == '\\' {
		let mut j = start + 2;
		while j < chars.len() && j <= start + 12 {
			if chars[j] == '\'' {
				return Some(j);
			}
			if chars[j] == '\n' {
				return None;
			}
			j += 1;
		}
		None
	} else if next != '\n' && chars.get(start + 2) == Some(&'\'') {
		Some(start + 2)
	} else {
		None
	}
}

/// Display width of a single line (tabs = 4 columns).
pub fn line_width(line: &str) -> usize {
	let mut width = 0usize;
	for ch in line.chars() {
		if ch == '\r' {
			continue;
		}
		width += if ch == '\t' {
			4
		} else {
			UnicodeWidthChar::width(ch).unwrap_or(0)
		};
	}
	width
}

pub fn classify_lines(source: &str) -> Vec<LineInfo> {
	let chars: Vec<char> = source.chars().collect();
	let mut lines: Vec<LineInfo> = Vec::new();
	let mut state = State::Normal;
	let mut info = LineInfo::default();
	info.starts_in_noncode = false;
	let mut i = 0usize;
	while i < chars.len() {
		let ch = chars[i];
		if ch == '\n' {
			lines.push(info);
			info = LineInfo::default();
			info.starts_in_noncode = noncode(state);
			i += 1;
			continue;
		}
		match state {
			State::Normal => {
				let next = chars.get(i + 1).copied();
				if ch == '/' && next == Some('/') {
					info.saw_comment = true;
					if info.has_code && info.trailing_comment_col.is_none() {
						info.trailing_comment_col = Some(info.full_width);
					}
					while i < chars.len() && chars[i] != '\n' {
						i += 1;
					}
					continue;
				}
				if ch == '/' && next == Some('*') {
					info.saw_comment = true;
					if info.has_code && info.trailing_comment_col.is_none() {
						info.trailing_comment_col = Some(info.full_width);
					}
					add_width(&mut info, '/');
					add_width(&mut info, '*');
					state = State::BlockComment(1);
					i += 2;
					continue;
				}
				if ch == '"' {
					info.has_code = true;
					add_width(&mut info, ch);
					state = State::String;
					i += 1;
					continue;
				}
				if ch == 'r' {
					let mut j = i + 1;
					let mut hashes = 0usize;
					while j < chars.len() && chars[j] == '#' {
						hashes += 1;
						j += 1;
					}
					if chars.get(j) == Some(&'"') {
						info.has_code = true;
						for _ in i..=j {
							add_width(&mut info, '#');
						}
						state = State::RawString(hashes);
						i = j + 1;
						continue;
					}
				}
				if ch == '\'' {
					if let Some(end) = char_literal_end(&chars, i) {
						info.has_code = true;
						for item in chars.iter().take(end + 1).skip(i) {
							add_width(&mut info, *item);
						}
						i = end + 1;
						continue;
					}
				}
				add_width(&mut info, ch);
				if !ch.is_whitespace() {
					info.has_code = true;
				}
				i += 1;
			}
			State::BlockComment(depth) => {
				let next = chars.get(i + 1).copied();
				if ch == '/' && next == Some('*') {
					add_width(&mut info, '/');
					add_width(&mut info, '*');
					state = State::BlockComment(depth + 1);
					i += 2;
				} else if ch == '*' && next == Some('/') {
					add_width(&mut info, '*');
					add_width(&mut info, '/');
					i += 2;
					if depth == 1 {
						state = State::Normal;
						info.trailing_comment_col = None;
					} else {
						state = State::BlockComment(depth - 1);
					}
				} else {
					add_width(&mut info, ch);
					i += 1;
				}
			}
			State::String => {
				if ch == '\\' {
					add_width(&mut info, ch);
					if let Some(next) = chars.get(i + 1).copied() {
						if next != '\n' {
							add_width(&mut info, next);
							i += 2;
						} else {
							i += 1;
						}
					} else {
						i += 1;
					}
				} else if ch == '"' {
					add_width(&mut info, ch);
					state = State::Normal;
					i += 1;
				} else {
					add_width(&mut info, ch);
					i += 1;
				}
			}
			State::RawString(hashes) => {
				if ch == '"' && (0..hashes).all(|offset| chars.get(i + 1 + offset) == Some(&'#')) {
					for _ in 0..=hashes {
						add_width(&mut info, '#');
					}
					state = State::Normal;
					i += 1 + hashes;
				} else {
					add_width(&mut info, ch);
					i += 1;
				}
			}
		}
	}
	if !chars.is_empty() && chars[chars.len() - 1] != '\n' {
		lines.push(info);
	}
	lines
}
