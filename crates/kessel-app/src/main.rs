#![allow(unused_parens)]
#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

use std::path::PathBuf;

use winit::event_loop::EventLoop;

mod app;
mod art;
mod outline;
mod paths;
mod platform;
mod qr;
mod session;
mod table;
mod ui;

fn main() -> anyhow::Result<()> {
	let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
	let args: Vec<String> = std::env::args().skip(1).collect();
	let data_dir = match paths::parse_data_dir_arg(&args, &cwd) {
		Ok(value) => value,
		Err(message) => {
			eprintln!("{message}");
			eprintln!("usage: kessel-sabacc [--data-dir <path>]");
			std::process::exit(2);
		}
	};
	let event_loop = EventLoop::new()?;
	let mut application = app::App::new(data_dir, platform::Platform::desktop());
	event_loop.run_app(&mut application)?;
	Ok(())
}
