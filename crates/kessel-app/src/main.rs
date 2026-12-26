#![allow(unused_parens)]
#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

use winit::event_loop::EventLoop;

mod app;
mod art;
mod session;
mod table;

fn main() -> anyhow::Result<()> {
	let event_loop = EventLoop::new()?;
	let mut application = app::App::new();
	event_loop.run_app(&mut application)?;
	Ok(())
}
