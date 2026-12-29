#![allow(unused_parens)]

use std::path::PathBuf;
use std::process::ExitCode;

use xtask::Severity;
use xtask::check_workspace;
use xtask::icons::generate_icons;

fn main() -> ExitCode {
	let mut args = std::env::args().skip(1);
	let command = args.next();
	if command.as_deref() == Some("icons") {
		let first = args.next();
		let (check, root_arg) = match first.as_deref() {
			Some("--check") => (true, args.next()),
			Some(_) => (false, first),
			None => (false, None),
		};
		if check && args.next().is_some() {
			eprintln!("usage: cargo run -p xtask -- icons [--check] [workspace-root]");
			return ExitCode::from(2);
		}
		let root = match root_arg {
			Some(value) => PathBuf::from(value),
			None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
		};
		return match generate_icons(&root, check) {
			Ok(count) => {
				if check {
					println!("icons: {count} files match");
				} else {
					println!("icons: wrote {count} files");
				}
				ExitCode::SUCCESS
			}
			Err(error) => {
				eprintln!("icons: {error:#}");
				ExitCode::FAILURE
			}
		};
	}
	if command.as_deref() != Some("style-check") {
		eprintln!("usage: cargo run -p xtask -- style-check [workspace-root]");
		eprintln!("       cargo run -p xtask -- icons [--check] [workspace-root]");
		return ExitCode::from(2);
	}
	let root = match args.next() {
		Some(value) => PathBuf::from(value),
		None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
	};
	let violations = check_workspace(&root);
	let mut errors = 0usize;
	let mut warnings = 0usize;
	for violation in &violations {
		match violation.severity {
			Severity::Error => errors += 1,
			Severity::Warning => warnings += 1,
		}
		println!(
			"{}:{}:{}: {} [{}] {}",
			violation.file,
			violation.line,
			violation.column,
			violation.severity.label(),
			violation.rule,
			violation.message
		);
	}
	println!("style-check: {errors} error(s), {warnings} warning(s)");
	if errors == 0 {
		ExitCode::SUCCESS
	} else {
		ExitCode::FAILURE
	}
}
