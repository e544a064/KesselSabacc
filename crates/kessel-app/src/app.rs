use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use anyhow::Context;
use anyhow::Result;
use egui::Align2;
use egui::Color32;
use egui::Context as EguiContext;
use egui::RichText;
use iroh::SecretKey;
use kessel_core::GameConfig;
use kessel_net::ClientEvent;
use kessel_net::ClientHandle;
use kessel_net::ClientStatus;
use kessel_net::HostEvent;
use kessel_net::HostHandle;
use kessel_net::HostSettings;
use kessel_net::SeatChoice;
use kessel_net::spawn_client_online;
use kessel_net::spawn_host;
use kessel_proto::LobbyState;
use kessel_proto::SeatKind;
use kessel_render::SceneRenderer;
use kessel_render::Shape;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::dpi::PhysicalSize;
use winit::event::ElementState;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::Key;
use winit::keyboard::NamedKey;
use winit::window::Window;
use winit::window::WindowId;

use crate::art::*;
use crate::platform::Platform;
use crate::session::TableSession;
use crate::session::seed_from_clock;
use crate::session::seats_from_lobby;
use crate::table::SceneOut;
use crate::table::TableScreen;
use crate::ui;
use crate::ui::Viewport;

const BUY_IN_CREDITS: u32 = 100;
const SOLO_BOT_DELAY_MS: u64 = 600;
const HOST_BOT_DELAY_MS: u64 = 700;

pub struct App {
	runtime: tokio::runtime::Runtime,
	identity: SecretKey,
	display_name: String,
	prefs: Option<PathBuf>,
	prefs_dirty: bool,
	card_style: CardStyle,
	platform: Platform,
	gfx: Option<Gfx>,
	screen: Screen,
	toast: Option<(String, Instant)>,
	started: Instant,
	fps_log: bool,
	fps_frames: u32,
	fps_elapsed: f32,
	fps_last: Instant,
	next_frame: Instant,
}

enum Screen {
	Menu,
	SoloSetup(SetupState),
	HostSetup(SetupState),
	HostLobby(HostLobby),
	Join(JoinScreen),
	ClientLobby(ClientLobby),
	Table(TableScreen),
}

#[derive(Clone)]
struct SetupState {
	seats: u8,
	chips: u8,
	early_reveal: bool,
}

impl Default for SetupState {
	fn default() -> SetupState {
		SetupState { seats: 2, chips: 6, early_reveal: false }
	}
}

struct HostLobby {
	handle: HostHandle,
	lobby: Option<LobbyState>,
	joins: Vec<PendingJoinUi>,
}

struct PendingJoinUi {
	request_id: u64,
	name: String,
	node: String,
}

struct JoinScreen {
	invite: String,
	client: Option<ClientHandle>,
	error: Option<String>,
}

struct ClientLobby {
	handle: ClientHandle,
	lobby: Option<LobbyState>,
	invite: String,
	status: Option<String>,
}

struct Gfx {
	window: Arc<Window>,
	surface: wgpu::Surface<'static>,
	device: wgpu::Device,
	queue: wgpu::Queue,
	config: wgpu::SurfaceConfiguration,
	scene: SceneRenderer,
	egui_ctx: EguiContext,
	egui_state: egui_winit::State,
	egui_renderer: egui_wgpu::Renderer,
}

impl Gfx {
	fn init(event_loop: &ActiveEventLoop) -> Result<Gfx> {
		let attributes = (
			Window::default_attributes()
			. with_title("Kessel Sabacc")
			. with_inner_size(LogicalSize::new(1280.0, 760.0))
			. with_min_inner_size(LogicalSize::new(420.0, 320.0))
		);
		let window = Arc::new(event_loop.create_window(attributes).context("create window")?);
		let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
		let surface = instance.create_surface(window.clone()).context("create surface")?;
		let adapter = (
			pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
				power_preference: wgpu::PowerPreference::HighPerformance,
				compatible_surface: Some(&surface),
				force_fallback_adapter: false,
				..Default::default()
			}))
			. context("no suitable graphics adapter")?
		);
		let limits = adapter.limits();
		let (device, queue) = (
			pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
				label: Some("kessel device"),
				required_limits: limits,
				..Default::default()
			}))
			. context("create graphics device")?
		);
		let size = window.inner_size();
		let caps = surface.get_capabilities(&adapter);
		let is_srgb = |format: wgpu::TextureFormat| {
			matches!(format, wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb)
		};
		let format = caps.formats.iter().copied().find(|format| is_srgb(*format)).unwrap_or(caps.formats[0]);
		let config = wgpu::SurfaceConfiguration {
			usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
			format,
			color_space: wgpu::SurfaceColorSpace::Auto,
			width: size.width.max(1),
			height: size.height.max(1),
			present_mode: wgpu::PresentMode::AutoVsync,
			alpha_mode: caps.alpha_modes[0],
			view_formats: Vec::new(),
			desired_maximum_frame_latency: 2,
		};
		surface.configure(&device, &config);
		let scene = SceneRenderer::new(&device, format);
		let egui_ctx = EguiContext::default();
		apply_theme(&egui_ctx);
		let egui_state = egui_winit::State::new(
			egui_ctx.clone(),
			egui::ViewportId::ROOT,
			&window,
			Some(window.scale_factor() as f32),
			None,
			None,
		);
		let egui_renderer = egui_wgpu::Renderer::new(
			&device,
			format,
			egui_wgpu::RendererOptions {
				msaa_samples: 1,
				depth_stencil_format: None,
				dithering: false,
				predictable_texture_filtering: false,
			},
		);
		Ok(Gfx { window, surface, device, queue, config, scene, egui_ctx, egui_state, egui_renderer })
	}

	fn resize(&mut self, size: PhysicalSize<u32>) {
		if size.width == 0 || size.height == 0 {
			return;
		}
		self.config.width = size.width;
		self.config.height = size.height;
		self.surface.configure(&self.device, &self.config);
	}
}

fn parse_prefs(text: &str) -> (String, CardStyle) {
	let mut lines = text.lines();
	let name = lines.next().unwrap_or("").trim().chars().take(20).collect();
	let mut style = CardStyle::Reference;
	for line in lines {
		if let Some(value) = line.trim().strip_prefix("cards=") {
			if value.eq_ignore_ascii_case("legible") {
				style = CardStyle::Legible;
			}
		}
	}
	(name, style)
}

impl App {
	pub fn new(data_dir_override: Option<PathBuf>, platform: Platform) -> App {
		let runtime = (
			tokio::runtime::Builder::new_multi_thread()
			. enable_all()
			. thread_name("kessel-net")
			. build()
			. expect("tokio runtime")
		);
		let directory = crate::paths::default_data_directory(data_dir_override);
		let (identity, prefs_path, initial_name, initial_style, prefs_error) = match directory {
			Some(dir) => {
				let (identity, identity_error) = match load_or_create_identity(&dir) {
					Ok(identity) => (identity, None),
					Err(err) => (
						SecretKey::generate(),
						Some(format!(
							"Could not use data folder {}: {err:#}. Identity lasts for this session only.",
							dir.display()
						)),
					),
				};
				let prefs = dir.join("prefs.txt");
				let (name, style) = (
					std::fs::read_to_string(&prefs)
					. map(|text| parse_prefs(&text))
					. unwrap_or_else(|_| (String::new(), CardStyle::Reference))
				);
				(identity, Some(prefs), name, style, identity_error)
			}
			None => (
				SecretKey::generate(),
				None,
				String::new(),
				CardStyle::Reference,
				Some("No data directory available; your identity lasts for this session only.".to_string()),
			),
		};
		let display_name = if initial_name.is_empty() { "Player".to_string() } else { initial_name };
		App {
			runtime,
			identity,
			display_name,
			prefs: prefs_path,
			prefs_dirty: false,
			card_style: initial_style,
			platform,
			gfx: None,
			screen: Screen::Menu,
			toast: prefs_error.map(|text| (text, Instant::now())),
			started: Instant::now(),
			fps_log: std::env::var_os("KESSEL_FPS_LOG").is_some(),
			fps_frames: 0,
			fps_elapsed: 0.0,
			fps_last: Instant::now(),
			next_frame: Instant::now(),
		}
	}

	fn show_toast(&mut self, text: impl Into<String>) {
		self.toast = Some((text.into(), Instant::now()));
	}

	fn save_name_if_dirty(&mut self) {
		if !self.prefs_dirty {
			return;
		}
		let trimmed: String = self.display_name.trim().chars().take(20).collect();
		self.display_name = if trimmed.is_empty() { "Player".to_string() } else { trimmed };
		self.prefs_dirty = false;
		if let Some(path) = &self.prefs {
			if let Some(parent) = path.parent() {
				let _ = std::fs::create_dir_all(parent);
			}
			let style = match self.card_style {
				CardStyle::Reference => "reference",
				CardStyle::Legible => "legible",
			};
			let _ = std::fs::write(path, format!("{}\ncards={}\n", self.display_name, style));
		}
	}

	fn start_host(&mut self, setup: SetupState) {
		self.save_name_if_dirty();
		let settings = HostSettings {
			seats: setup.seats,
			starting_chips: setup.chips,
			early_reveal_on_all_stand: setup.early_reveal,
			buy_in_credits: BUY_IN_CREDITS,
			bot_delay_ms: HOST_BOT_DELAY_MS,
		};
		let handle = spawn_host(
			self.runtime.handle(),
			self.identity.clone(),
			self.display_name.clone(),
			settings,
		);
		self.screen = Screen::HostLobby(HostLobby { handle, lobby: None, joins: Vec::new() });
	}

	fn start_solo(&mut self, setup: SetupState) {
		self.save_name_if_dirty();
		let config = GameConfig {
			seats: setup.seats,
			starting_chips: setup.chips,
			early_reveal_on_all_stand: setup.early_reveal,
			buy_in_credits: BUY_IN_CREDITS,
		};
		match TableSession::solo(config, seed_from_clock(), SOLO_BOT_DELAY_MS) {
			Some(session) => self.screen = Screen::Table(TableScreen::new(session)),
			None => self.show_toast("Could not start a game with those settings."),
		}
	}

	fn handle_back(&mut self, event_loop: &ActiveEventLoop) {
		let mut to_menu = false;
		let mut exit = false;
		match &mut self.screen {
			Screen::Menu => {
				if !self.platform.move_task_to_back() {
					exit = true;
				}
			}
			Screen::SoloSetup(_) | Screen::HostSetup(_) => to_menu = true,
			Screen::HostLobby(lobby) => {
				lobby.handle.shutdown();
				to_menu = true;
			}
			Screen::Join(join) => {
				if let Some(client) = &join.client {
					client.shutdown();
				}
				to_menu = true;
			}
			Screen::ClientLobby(lobby) => {
				lobby.handle.shutdown();
				to_menu = true;
			}
			Screen::Table(table) => table.handle_back(),
		}
		if exit {
			self.shutdown_sessions();
			self.save_name_if_dirty();
			event_loop.exit();
		}
		if to_menu {
			self.screen = Screen::Menu;
		}
	}

	fn shutdown_sessions(&mut self) {
		match &self.screen {
			Screen::Table(table) => table.shutdown(),
			Screen::HostLobby(lobby) => lobby.handle.shutdown(),
			Screen::ClientLobby(lobby) => lobby.handle.shutdown(),
			Screen::Join(join) => {
				if let Some(client) = &join.client {
					client.shutdown();
				}
			}
			_ => {}
		}
	}

	/// Poll networking/bot events and perform screen transitions.
	fn pump(&mut self) {
		let now = Instant::now();
		if let Some((_, at)) = &self.toast {
			if now.duration_since(*at) > Duration::from_secs(4) {
				self.toast = None;
			}
		}

		// Table.
		let mut leave = false;
		if let Screen::Table(table) = &mut self.screen {
			table.poll();
			if let Some((text, _)) = table.session.notice.take() {
				self.toast = Some((text, Instant::now()));
			}
			leave = table.leave_requested;
		}
		if leave {
			if let Screen::Table(table) = std::mem::replace(&mut self.screen, Screen::Menu) {
				table.shutdown();
			}
		}

		// Host lobby.
		if matches!(self.screen, Screen::HostLobby(_)) {
			let Screen::HostLobby(mut lobby) = std::mem::replace(&mut self.screen, Screen::Menu) else {
				return;
			};
			let mut events = Vec::new();
			while let Ok(event) = lobby.handle.events.try_recv() {
				events.push(event);
			}
			for event in events {
				match event {
					HostEvent::Lobby(state) => lobby.lobby = Some(state),
					HostEvent::JoinRequest { request_id, name, node } => {
						lobby.joins.push(PendingJoinUi { request_id, name, node });
					}
					HostEvent::View(view) => {
						let seats = lobby.lobby.as_ref().map(seats_from_lobby).unwrap_or_default();
						self.screen = Screen::Table(TableScreen::new(TableSession::host(
							view,
							seats,
							lobby.handle,
						)));
						return;
					}
					HostEvent::Notice(text) | HostEvent::Error(text) => {
						self.toast = Some((text, Instant::now()));
					}
					HostEvent::SeatUpdate { .. } => {}
				}
			}
			self.screen = Screen::HostLobby(lobby);
		}

		// Joining (connecting and waiting for approval).
		if matches!(self.screen, Screen::Join(_)) {
			let Screen::Join(mut join) = std::mem::replace(&mut self.screen, Screen::Menu) else {
				return;
			};
			if let Some(client) = join.client.as_mut() {
				let mut events = Vec::new();
				while let Ok(event) = client.events.try_recv() {
					events.push(event);
				}
				for event in events {
					match event {
						ClientEvent::Lobby(state) => {
							if let Some(handle) = join.client.take() {
								self.screen = Screen::ClientLobby(ClientLobby {
									handle,
									lobby: Some(state),
									invite: join.invite.clone(),
									status: None,
								});
								return;
							}
						}
						ClientEvent::Rejected(reason) | ClientEvent::Lost(reason) => {
							join.error = Some(reason);
							join.client = None;
						}
						_ => {}
					}
				}
			}
			self.screen = Screen::Join(join);
		}

		// Client lobby.
		if matches!(self.screen, Screen::ClientLobby(_)) {
			let Screen::ClientLobby(mut lobby) = std::mem::replace(&mut self.screen, Screen::Menu) else {
				return;
			};
			let mut events = Vec::new();
			while let Ok(event) = lobby.handle.events.try_recv() {
				events.push(event);
			}
			for event in events {
				match event {
					ClientEvent::Lobby(state) => lobby.lobby = Some(state),
					ClientEvent::View(view) => {
						let seats = lobby.lobby.as_ref().map(seats_from_lobby).unwrap_or_default();
						self.screen = Screen::Table(TableScreen::new(TableSession::client(
							view,
							seats,
							lobby.handle,
						)));
						return;
					}
					ClientEvent::Rejected(reason) | ClientEvent::Lost(reason) => {
						self.show_toast(reason.clone());
						self.screen = Screen::Join(JoinScreen {
							invite: lobby.invite.clone(),
							client: None,
							error: Some(reason),
						});
						return;
					}
					ClientEvent::Notice(text) => {
						self.toast = Some((text, Instant::now()));
					}
					ClientEvent::Status(status) => {
						lobby.status = match status {
							ClientStatus::Online { .. } => None,
							ClientStatus::Connecting => Some("Connecting...".to_string()),
							ClientStatus::Reconnecting { attempt } => {
								Some(format!(
									"Connection to the host lost - reconnecting (attempt {attempt})..."
								))
							}
						};
					}
					ClientEvent::SeatUpdate { .. } => {}
				}
			}
			self.screen = Screen::ClientLobby(lobby);
		}
	}

	// ---- frame -------------------------------------------------------------------

	fn frame(&mut self) {
		self.pump();
		// Acquire the swap chain image before running the UI so a skipped frame never drops
		// unstaged texture deltas.
		let frame = {
			let Some(gfx) = self.gfx.as_mut() else {
				return;
			};
			match gfx.surface.get_current_texture() {
				wgpu::CurrentSurfaceTexture::Success(frame)
				| wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
				wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
					gfx.surface.configure(&gfx.device, &gfx.config);
					return;
				}
				wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return,
				_ => return,
			}
		};
		let (logical_size, insets, raw_input, egui_ctx) = {
			let Some(gfx) = self.gfx.as_mut() else {
				return;
			};
			let ppp = gfx.egui_ctx.pixels_per_point();
			let window_px = [gfx.config.width as f32, gfx.config.height as f32];
			let size = [window_px[0] / ppp, window_px[1] / ppp];
			let insets = self.platform.insets(window_px, ppp);
			let raw_input = gfx.egui_state.take_egui_input(&gfx.window);
			(size, insets, raw_input, gfx.egui_ctx.clone())
		};
		let viewport = Viewport::new(logical_size, insets, touch_ui());
		let mut out = SceneOut::default();
		let mut full_output = egui_ctx.run_ui(raw_input, |root| {
			self.ui(root, &mut out, viewport);
		});
		self.pump();
		let Some(gfx) = self.gfx.as_mut() else {
			full_output.textures_delta.clear();
			return;
		};
		let ppp = full_output.pixels_per_point;
		gfx.egui_state.handle_platform_output(&gfx.window, full_output.platform_output);
		let primitives = egui_ctx.tessellate(full_output.shapes, ppp);
		let screen_descriptor = egui_wgpu::ScreenDescriptor {
			size_in_pixels: [gfx.config.width, gfx.config.height],
			pixels_per_point: ppp,
		};
		for (id, deltas) in &full_output.textures_delta.set {
			for delta in deltas {
				gfx.egui_renderer.update_texture(&gfx.device, &gfx.queue, *id, delta);
			}
		}
		let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
		let mut encoder = (
			gfx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("kessel frame") })
		);
		// Linear clear colour matching the menu backdrop.
		let clear = wgpu::Color { r: 0.0024, g: 0.0027, b: 0.0046, a: 1.0 };
		{
			let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
				label: Some("kessel scene pass"),
				color_attachments: &[Some(wgpu::RenderPassColorAttachment {
					view: &view,
					resolve_target: None,
					ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
					depth_slice: None,
				})],
				depth_stencil_attachment: None,
				timestamp_writes: None,
				occlusion_query_set: None,
				multiview_mask: None,
			});
			if !out.shapes.is_empty() {
				gfx.scene.draw(&gfx.device, &gfx.queue, &mut pass, &out.shapes, logical_size, ppp);
			}
		}
		let user_buffers = (
			gfx
			. egui_renderer
			. update_buffers(&gfx.device, &gfx.queue, &mut encoder, &primitives, &screen_descriptor)
		);
		{
			let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
				label: Some("kessel egui pass"),
				color_attachments: &[Some(wgpu::RenderPassColorAttachment {
					view: &view,
					resolve_target: None,
					ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
					depth_slice: None,
				})],
				depth_stencil_attachment: None,
				timestamp_writes: None,
				occlusion_query_set: None,
				multiview_mask: None,
			});
			let mut pass = pass.forget_lifetime();
			gfx.egui_renderer.render(&mut pass, &primitives, &screen_descriptor);
		}
		let mut buffers = user_buffers;
		buffers.push(encoder.finish());
		gfx.queue.submit(buffers);
		gfx.window.pre_present_notify();
		gfx.queue.present(frame);
		let freed: Vec<egui::TextureId> = full_output.textures_delta.free.iter().copied().collect();
		for id in freed {
			gfx.egui_renderer.free_texture(&id);
		}
		full_output.textures_delta.clear();
		if self.fps_log {
			let now = Instant::now();
			self.fps_elapsed += now.duration_since(self.fps_last).as_secs_f32();
			self.fps_last = now;
			self.fps_frames += 1;
			if self.fps_frames >= 120 {
				let frames = self.fps_frames as f32;
				eprintln!(
					"fps {:.1}  avg frame {:.2} ms  ({}x{})",
					frames / self.fps_elapsed,
					self.fps_elapsed * 1000.0 / frames,
					gfx.config.width,
					gfx.config.height
				);
				self.fps_frames = 0;
				self.fps_elapsed = 0.0;
			}
		}
	}

	fn ui(&mut self, root: &mut egui::Ui, out: &mut SceneOut, viewport: Viewport) {
		self.pump();
		let ctx = root.ctx().clone();
		let now = Instant::now();
		let [w, _] = viewport.content_size();

		// Menu-style backdrop for everything except the table.
		if !matches!(self.screen, Screen::Table(_)) {
			let [full_w, full_h] = viewport.size;
			menu_backdrop(&mut out.shapes, full_w, full_h, now.duration_since(self.started).as_secs_f32());
		}

		let runtime_handle = self.runtime.handle().clone();
		let identity = self.identity.clone();
		let display_name = self.display_name.clone();
		let platform = self.platform.clone();
		let mut next_screen: Option<Screen> = None;
		let mut toast: Option<String> = None;
		let style_before = self.card_style;
		self.save_name_if_dirty();

		match &mut self.screen {
			Screen::Menu => {
				let mut go: Option<Screen> = None;
				menu_screen(
					root,
					viewport,
					&mut self.display_name,
					&mut self.prefs_dirty,
					&mut self.card_style,
					&mut go,
				);
				next_screen = go;
			}
			Screen::SoloSetup(setup) => {
				let mut start = false;
				let mut back = false;
				setup_screen(
					root,
					viewport,
					setup,
					"Solo vs Bots",
					"Start Game",
					&mut start,
					&mut back,
					true,
				);
				if start {
					let chosen = setup.clone();
					self.start_solo(chosen);
				} else if back {
					next_screen = Some(Screen::Menu);
				}
			}
			Screen::HostSetup(setup) => {
				let mut start = false;
				let mut back = false;
				setup_screen(
					root,
					viewport,
					setup,
					"Host Online Game",
					"Create Table",
					&mut start,
					&mut back,
					false,
				);
				if start {
					let chosen = setup.clone();
					self.start_host(chosen);
				} else if back {
					next_screen = Some(Screen::Menu);
				}
			}
			Screen::HostLobby(lobby) => {
				let mut leave = false;
				lobby_ui(root, viewport, lobby, &mut leave, &mut toast, &platform);
				if leave {
					lobby.handle.shutdown();
					next_screen = Some(Screen::Menu);
				}
			}
			Screen::Join(join) => {
				let mut back = false;
				let mut join_now = false;
				join_ui(root, viewport, join, &mut back, &mut join_now, &platform);
				if back {
					if let Some(client) = &join.client {
						client.shutdown();
					}
					next_screen = Some(Screen::Menu);
				} else if join_now {
					let invite = join.invite.trim().to_string();
					let handle = spawn_client_online(
						&runtime_handle,
						identity.clone(),
						invite,
						display_name.clone(),
					);
					join.client = Some(handle);
					join.error = None;
				}
			}
			Screen::ClientLobby(lobby) => {
				let mut leave = false;
				client_lobby_ui(root, viewport, lobby, &mut leave);
				if leave {
					lobby.handle.shutdown();
					next_screen = Some(Screen::Menu);
				}
			}
			Screen::Table(table) => {
				table.render(&ctx, out, viewport, &mut self.card_style);
			}
		}

		if self.card_style != style_before {
			self.prefs_dirty = true;
		}
		self.save_name_if_dirty();
		if let Some(screen) = next_screen {
			self.screen = screen;
		}
		if let Some(text) = toast {
			self.toast = Some((text, Instant::now()));
		}
		// Global toast.
		if let Some((text, at)) = &self.toast {
			if at.elapsed() < Duration::from_secs(4) {
				let font = (w / 80.0).clamp(11.0, 15.0);
				let [offset_x, _] = viewport.content_center_offset();
				let bottom = -64.0 - viewport.insets.bottom;
				egui::Area::new(egui::Id::unique("toast"))
				. order(egui::Order::Tooltip)
				. anchor(Align2::CENTER_BOTTOM, [offset_x, bottom])
				. show(&ctx, |ui| {
					egui::Frame::new()
					. fill(Color32::from_rgba_unmultiplied(22, 26, 40, 245))
					. stroke(egui::Stroke::new(1.0, c32(GOLD_SOFT)))
					. corner_radius(egui::CornerRadius::same(10))
					. inner_margin(egui::Margin::symmetric(14, 8))
					. show(ui, |ui| {
						ui.label(RichText::new(text).size(font).color(c32(CREAM)));
					});
				});
			}
		}
	}
}

impl ApplicationHandler for App {
	fn resumed(&mut self, event_loop: &ActiveEventLoop) {
		if self.gfx.is_some() {
			return;
		}
		match Gfx::init(event_loop) {
			Ok(gfx) => {
				gfx.window.request_redraw();
				self.gfx = Some(gfx);
			}
			Err(err) => {
				let message = format!("Could not start graphics: {err:#}");
				self.platform.show_fatal_error("Kessel Sabacc - graphics error", &message);
				event_loop.exit();
			}
		}
	}

	fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
		// Android destroys the native surface while paused; drop the window/surface and
		// recreate them on the next resumed event while keeping all game state in memory.
		self.gfx = None;
		self.save_name_if_dirty();
	}

	fn window_event(&mut self, event_loop: &ActiveEventLoop, _window_id: WindowId, event: WindowEvent) {
		let Some(gfx) = self.gfx.as_mut() else {
			return;
		};
		let _ = gfx.egui_state.on_window_event(&gfx.window, &event);
		match event {
			WindowEvent::CloseRequested => {
				self.shutdown_sessions();
				event_loop.exit();
			}
			WindowEvent::KeyboardInput { event, .. } => {
				let back = (
					event.state == ElementState::Pressed
					&& !event.repeat
					&& matches!(event.logical_key, Key::Named(NamedKey::BrowserBack))
				);
				if back {
					self.handle_back(event_loop);
				}
			}
			WindowEvent::Resized(size) => {
				gfx.resize(size);
				gfx.window.request_redraw();
			}
			WindowEvent::RedrawRequested => {
				self.frame();
			}
			_ => {}
		}
	}

	fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
		// Pace redraws at ~60 Hz instead of spinning when the presentation queue does not vsync.
		let now = Instant::now();
		if now >= self.next_frame {
			self.next_frame = now + Duration::from_micros(16_666);
			if let Some(gfx) = &self.gfx {
				gfx.window.request_redraw();
			}
		}
		event_loop.set_control_flow(winit::event_loop::ControlFlow::WaitUntil(self.next_frame));
	}

	fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
		self.shutdown_sessions();
		self.save_name_if_dirty();
	}
}

// ---- shared UI -------------------------------------------------------------------

fn apply_theme(ctx: &EguiContext) {
	let mut visuals = egui::Visuals::dark();
	visuals.window_fill = Color32::from_rgba_unmultiplied(14, 18, 28, 255);
	visuals.window_stroke = egui::Stroke::new(1.0, c32(GOLD_SOFT));
	visuals.window_corner_radius = egui::CornerRadius::same(14);
	visuals.panel_fill = Color32::TRANSPARENT;
	visuals.widgets.inactive.bg_fill = Color32::from_rgb(28, 34, 50);
	visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(24, 29, 44);
	visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, c32(CREAM));
	visuals.widgets.hovered.bg_fill = Color32::from_rgb(46, 54, 78);
	visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, c32(GOLD));
	visuals.widgets.active.bg_fill = Color32::from_rgb(70, 56, 32);
	visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, c32(GOLD));
	visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(170, 132, 60, 120);
	visuals.override_text_color = Some(c32(CREAM));
	ctx.set_visuals(visuals);
	ctx.all_styles_mut(|style| {
		style.spacing.item_spacing = egui::vec2(8.0, 6.0);
		style.spacing.button_padding = egui::vec2(10.0, 5.0);
	});
}

fn menu_backdrop(shapes: &mut Vec<Shape>, w: f32, h: f32, seconds: f32) {
	shapes.push(Shape::rect([w * 0.5, h * 0.5], [w + 4.0, h + 4.0], 0.0, BG_DARK));
	shapes.push(Shape::ellipse([w * 0.5, h * 0.58], [w * 0.60, h * 0.68], FELT.with_alpha(0.55)));
	shapes.push(Shape::ellipse([w * 0.5, h * 0.58], [w * 0.48, h * 0.52], FELT_LIGHT.with_alpha(0.22)));
	for index in 0..30 {
		let x = ((index as f32 * 0.618_034 + 0.11) % 1.0) * w;
		let y = ((index as f32 * 0.377_1 + 0.07) % 1.0) * h;
		let twinkle = 0.22 + 0.22 * (seconds * (0.35 + (index % 5) as f32 * 0.11) + index as f32).sin();
		shapes.push(Shape::circle([x, y], 1.2 + (index % 3) as f32 * 0.6, GOLD.with_alpha(twinkle)));
	}
}

fn theme_font(w: f32) -> f32 {
	(w / 80.0).clamp(11.5, 16.0)
}

fn touch_ui() -> bool {
	cfg!(target_os = "android") || std::env::var_os("KESSEL_TOUCH_UI").is_some()
}

fn menu_screen(
	ui: &mut egui::Ui,
	viewport: Viewport,
	display_name: &mut String,
	prefs_dirty: &mut bool,
	card_style: &mut CardStyle,
	go: &mut Option<Screen>,
) {
	let [w, h] = viewport.content_size();
	let compact = h < 520.0;
	let title_size = (w * 0.068).clamp(28.0, 64.0).min((h * 0.10).max(24.0));
	let font = theme_font(w);
	let small = (font * 0.85).max(10.0);
	egui::CentralPanel::default()
	. frame(viewport.screen_frame())
	. show(ui, |ui| {
		egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
			ui.vertical_centered(|ui| {
				ui.add_space(if compact { 6.0 } else { (h * 0.09).max(16.0) });
				ui.label(RichText::new("KESSEL SABACC").size(title_size).strong().color(c32(GOLD)));
				if !compact {
					ui
					. label(
						RichText::new("A game of chance, nerve and the Imperial Tax")
						. size((font * 1.05).max(11.0))
						. color(c32(TEXT_DIM)),
					);
				}
				ui.add_space(if compact { 8.0 } else { (h * 0.055).max(14.0) });
				egui::Frame::new()
				. fill(Color32::from_rgba_unmultiplied(12, 16, 26, 236))
				. stroke(egui::Stroke::new(1.0, c32(GOLD_SOFT)))
				. corner_radius(egui::CornerRadius::same(18))
				. inner_margin(egui::Margin::same(if compact { 10 } else { 22 }))
				. show(ui, |ui| {
					let width = viewport.fit_width((w * 0.36).clamp(250.0, 380.0), 30.0);
					ui.set_width(width);
					ui.vertical(|ui| {
						ui.label(RichText::new("Your name").size(small).color(c32(TEXT_DIM)));
						let input_height = viewport.touch_height((font * 1.9).max(26.0));
						if (
							ui
							. add_sized(
								[width, input_height],
								egui::TextEdit::singleline(display_name)
								. desired_width(width)
								. font(egui::FontId::proportional(font)),
							)
							. changed()
						) {
							*prefs_dirty = true;
						}
						ui.add_space(if compact { 6.0 } else { 12.0 });
						let height = viewport.touch_height(
							(font * 2.5).max(if compact { 27.0 } else { 32.0 }),
						);
						if (
							ui
							. add(
								egui::Button::new(RichText::new("Solo vs Bots").size(font * 1.05).strong())
								. min_size(egui::vec2(width, height)),
							)
							. clicked()
						) {
							*go = Some(Screen::SoloSetup(SetupState::default()));
						}
						ui.add_space(if compact { 4.0 } else { 6.0 });
						if (
							ui
							. add(
								egui::Button::new(
									RichText::new("Host Online Game").size(font * 1.05).strong(),
								)
								. min_size(egui::vec2(width, height)),
							)
							. clicked()
						) {
							*go = Some(Screen::HostSetup(SetupState::default()));
						}
						ui.add_space(if compact { 4.0 } else { 6.0 });
						if (
							ui
							. add(
								egui::Button::new(RichText::new("Join Game").size(font * 1.05).strong())
								. min_size(egui::vec2(width, height)),
							)
							. clicked()
						) {
							*go = (
								Some(
									Screen::Join(
										JoinScreen { invite: String::new(), client: None, error: None },
									),
								)
							);
						}
						ui.add_space(if compact { 4.0 } else { 6.0 });
						let style_label = match *card_style {
							CardStyle::Reference => "Cards: Reference design",
							CardStyle::Legible => "Cards: More legible",
						};
						if (
							ui
							. add(
								egui::Button::new(
									RichText::new(style_label).size(font * 0.92).color(c32(GOLD)),
								)
								. min_size(egui::vec2(width, height)),
							)
							. clicked()
						) {
							*card_style = match *card_style {
								CardStyle::Reference => CardStyle::Legible,
								CardStyle::Legible => CardStyle::Reference,
							};
							*prefs_dirty = true;
						}
						if !compact {
							ui.add_space(12.0);
							ui.label(RichText::new("2-4 players  -  online tables are peer-to-peer over iroh  -  the host is the referee").size(small).color(c32(TEXT_DIM)));
						}
					});
				});
				if !compact {
					ui.add_space(12.0);
					ui
					. label(
						RichText::new("v0.1  -  desktop and Android  -  touch-ready tables")
						. size(small)
						. color(c32(TEXT_DIM)),
					);
					ui.add_space(4.0);
					ui.add(
						egui::Label::new(
							RichText::new(
								"Unofficial non-commercial fan project. Not affiliated with or endorsed by Lucasfilm or Disney.",
							)
							. size((small * 0.9).max(9.0))
							. color(c32(TEXT_DIM)),
						)
						. wrap(),
					);
				}
			});
		});
	});
}

fn setup_screen(
	ui: &mut egui::Ui,
	viewport: Viewport,
	setup: &mut SetupState,
	title: &str,
	start_label: &str,
	start: &mut bool,
	back: &mut bool,
	solo: bool,
) {
	let [w, h] = viewport.content_size();
	let compact = h < 560.0;
	let font = theme_font(w);
	let small = (font * 0.85).max(10.0);
	let title_size = (w * 0.04).clamp(22.0, 40.0).min((h * 0.085).max(22.0));
	egui::CentralPanel::default()
	. frame(viewport.screen_frame())
	. show(ui, |ui| {
		egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
			ui.vertical_centered(|ui| {
				ui.add_space(if compact { 6.0 } else { (h * 0.08).max(12.0) });
				ui.label(RichText::new(title).size(title_size).strong().color(c32(GOLD)));
				ui.add_space(if compact { 6.0 } else { 14.0 });
				egui::Frame::new()
				. fill(Color32::from_rgba_unmultiplied(12, 16, 26, 236))
				. stroke(egui::Stroke::new(1.0, c32(GOLD_SOFT)))
				. corner_radius(egui::CornerRadius::same(18))
				. inner_margin(egui::Margin::same(if compact { 10 } else { 22 }))
				. show(ui, |ui| {
					let width = viewport.fit_width((w * 0.42).clamp(290.0, 470.0), 24.0);
					ui.set_width(width);
					ui.vertical(|ui| {
						if !compact {
							if solo {
								ui.label(RichText::new("You take seat 1 against bots. You draft tokens and play your own turns; bots pick from the same redacted view a human client would get.").size(small).color(c32(TEXT_DIM)));
							} else {
								ui.label(RichText::new("You are seat 1 and the referee. Open seats for friends (they join with your invite code) or fill them with bots. Bots act for the host machine.").size(small).color(c32(TEXT_DIM)));
							}
							ui.add_space(8.0);
						}
						ui.horizontal_wrapped(|ui| {
							ui.label(RichText::new("Players").size(font).strong());
							for value in [2u8, 3, 4] {
								if (
									ui
									. add(ui::choice_button(
										setup.seats == value,
										value.to_string(),
										font,
										viewport,
									))
									. clicked()
								) {
									setup.seats = value;
								}
							}
						});
						ui.horizontal_wrapped(|ui| {
							ui.label(RichText::new("Starting chips").size(font).strong());
							for value in 4u8..=8 {
								if (
									ui
									. add(ui::choice_button(
										setup.chips == value,
										value.to_string(),
										font,
										viewport,
									))
									. clicked()
								) {
									setup.chips = value;
								}
							}
						});
						ui.add_sized(
							[width, viewport.touch_height(22.0)],
							egui::Checkbox::new(
								&mut setup.early_reveal,
								RichText::new("Early reveal if everyone stands").size(font),
							),
						);
						if !compact {
							ui.label(RichText::new("Variant: if all players choose Stand through one full turn cycle with no draw in between, the round reveals immediately. Forced Stands count.").size(small).color(c32(TEXT_DIM)));
							ui.add_space(6.0);
							ui.label(RichText::new(format!("Buy-in: {} credits per seat, paid to the game winner (cosmetic). 16 shift tokens, pick 3, single use.", BUY_IN_CREDITS)).size(small).color(c32(TEXT_DIM)));
						}
						ui.add_space(if compact { 6.0 } else { 12.0 });
						let height = viewport.touch_height(
							(font * 2.5).max(if compact { 27.0 } else { 32.0 }),
						);
						if (
							ui
							. add(
								egui::Button::new(RichText::new(start_label).size(font * 1.05).strong())
								. min_size(egui::vec2(width, height)),
							)
							. clicked()
						) {
							*start = true;
						}
						ui.add_space(if compact { 4.0 } else { 6.0 });
						if (
							ui
							. add(
								egui::Button::new(RichText::new("Back").size(font))
								. min_size(egui::vec2(width, height)),
							)
							. clicked()
						) {
							*back = true;
						}
					});
				});
			});
		});
	});
}

fn lobby_ui(
	ui: &mut egui::Ui,
	viewport: Viewport,
	lobby: &mut HostLobby,
	leave: &mut bool,
	toast: &mut Option<String>,
	platform: &Platform,
) {
	let [w, h] = viewport.content_size();
	let font = theme_font(w);
	let small = (font * 0.85).max(10.0);
	let title_size = (w * 0.038).clamp(22.0, 38.0);
	let mut start = false;
	let mut changed = false;
	let mut handled_requests: Vec<u64> = Vec::new();
	egui::CentralPanel::default()
	. frame(viewport.screen_frame())
	. show(ui, |ui| {
		ui.vertical_centered(|ui| {
			ui.add_space((h * 0.025).max(6.0));
			ui.label(RichText::new("Hosting a table").size(title_size).strong().color(c32(GOLD)));
			ui.add_space(8.0);
			let Some(state) = lobby.lobby.as_ref() else {
				ui
				. label(
					RichText::new("Starting the table and contacting the network...")
					. size(font)
					. color(c32(TEXT_DIM)),
				);
				return;
			};
			let list_height = (h - 72.0).max(120.0);
			egui::ScrollArea::vertical()
			. max_height(list_height)
			. auto_shrink([false, true])
			. show(ui, |ui| {
				egui::Frame::new()
				. fill(Color32::from_rgba_unmultiplied(12, 16, 26, 236))
				. stroke(egui::Stroke::new(1.0, c32(GOLD_SOFT)))
				. corner_radius(egui::CornerRadius::same(18))
				. inner_margin(egui::Margin::same(if viewport.touch { 12 } else { 20 }))
				. show(ui, |ui| {
					let width = viewport.fit_width((w * 0.56).clamp(300.0, 640.0), 24.0);
					ui.set_width(width);
					ui.vertical(|ui| {
						// Invite code.
						ui.horizontal_wrapped(|ui| {
							ui.label(RichText::new("Invite code").size(font).strong().color(c32(GOLD)));
							if ui.add(ui::button("Copy invite", font, viewport)).clicked() {
								let text = state.invite.clone();
								if platform.has_native_clipboard() {
									platform.copy_text(&text);
								} else {
									ui.ctx().copy_text(text);
								}
								*toast = Some("Invite code copied to the clipboard.".to_string());
							}
						});
						egui::Frame::new()
						. fill(Color32::from_rgba_unmultiplied(6, 8, 14, 255))
						. stroke(egui::Stroke::new(1.0, Color32::from_rgb(60, 70, 96)))
						. corner_radius(egui::CornerRadius::same(8))
						. inner_margin(egui::Margin::same(10))
						. show(ui, |ui| {
							ui
							. add(
								egui::Label::new(
									RichText::new(&state.invite)
									. monospace()
									. size((small * 1.05).max(10.0))
									. color(c32(CREAM)),
								)
								. wrap(),
							);
						});
						ui.label(RichText::new("Friends choose 'Join Game' and paste this code. Keep this window open: you are the host and referee. If you leave, the table closes.").size(small).color(c32(TEXT_DIM)));
						ui.add_space(10.0);

						// Join requests.
						if !lobby.joins.is_empty() {
							ui.label(RichText::new("Join requests").size(font).strong().color(c32(GOLD)));
							let open_seats: Vec<u8> = (
								state
								. seats
								. iter()
								. enumerate()
								. filter(|(index, seat)| *index > 0 && seat.kind == SeatKind::Open)
								. map(|(index, _)| index as u8)
								. collect()
							);
							for request in &lobby.joins {
								ui.horizontal_wrapped(|ui| {
									ui.label(RichText::new(format!(
										"{} ({}) wants to join:",
										request.name,
										request.node,
									)).size(small).color(c32(CREAM)));
									for seat in &open_seats {
										if (
											ui
											. add(ui::button(
												format!("Admit to seat {}", seat + 1),
												small,
												viewport,
											))
											. clicked()
										) {
											lobby.handle.approve_join(request.request_id, *seat);
											handled_requests.push(request.request_id);
										}
									}
									if ui.add(ui::button("Decline", small, viewport)).clicked() {
										lobby.handle.reject_join(request.request_id);
										handled_requests.push(request.request_id);
									}
								});
							}
							ui.add_space(8.0);
						}

						// Seats.
						ui.label(RichText::new("Seats").size(font).strong().color(c32(GOLD)));
						for (index, seat) in state.seats.iter().enumerate() {
							ui.horizontal_wrapped(|ui| {
								let (kind_text, color) = match seat.kind {
									SeatKind::Human => (
										if seat.connected {
											"human - online".to_string()
										} else {
											"human - offline".to_string()
										},
										if seat.connected { GOOD } else { DANGER },
									),
									SeatKind::Bot => ("bot".to_string(), TEXT_DIM),
									SeatKind::Open => ("open seat".to_string(), GOLD),
								};
								ui.label(RichText::new(format!(
									"Seat {}: {} ({})",
									index + 1,
									if seat.name.is_empty() {
										"empty".to_string()
									} else {
										seat.name.clone()
									},
									kind_text,
								)).size(font).color(c32(color)));
								if index > 0 {
									let label = match seat.kind {
										SeatKind::Bot => "Open seat",
										SeatKind::Open => "Fill with bot",
										SeatKind::Human => "Remove player",
									};
									if ui.add(ui::button(label, small, viewport)).clicked() {
										let choice = if seat.kind == SeatKind::Bot {
											SeatChoice::Open
										} else {
											SeatChoice::Bot
										};
										lobby.handle.set_seat_choice(index as u8, choice);
									}
								} else {
									ui.label(RichText::new("(you)").size(small).color(c32(TEXT_DIM)));
								}
							});
						}
						ui.add_space(8.0);

						// Table settings.
						ui.horizontal_wrapped(|ui| {
							ui.label(RichText::new("Starting chips").size(font).strong());
							for value in 4u8..=8 {
								if (
									ui
									. add(ui::choice_button(
										state.config.starting_chips == value,
										value.to_string(),
										font,
										viewport,
									))
									. clicked()
									&& state.config.starting_chips != value
								) {
									lobby.handle.set_config(value, state.config.early_reveal_on_all_stand);
									changed = true;
								}
							}
						});
						let mut early = state.config.early_reveal_on_all_stand;
						if (
							ui
							. add_sized(
								[width, viewport.touch_height(22.0)],
								egui::Checkbox::new(
									&mut early,
									RichText::new("Early reveal if everyone stands").size(font),
								),
							)
							. changed()
						) {
							lobby.handle.set_config(state.config.starting_chips, early);
							changed = true;
						}
						ui.label(RichText::new("Start when every seat is either a bot or a connected player. Join requests can be admitted to open seats.").size(small).color(c32(TEXT_DIM)));
						ui.add_space(12.0);
						ui.horizontal_wrapped(|ui| {
							let height = viewport.touch_height((font * 2.7).max(32.0));
							if (
								ui
								. add(
									egui::Button::new(RichText::new("Start Game").size(font * 1.05).strong())
									. min_size(egui::vec2((width - 120.0).max(160.0), height)),
								)
								. clicked()
							) {
								start = true;
							}
							if (
								ui
								. add(
									egui::Button::new(RichText::new("Close table").size(font))
									. min_size(egui::vec2(110.0, height)),
								)
								. clicked()
							) {
								*leave = true;
							}
						});
					});
				});
			});
		});
	});
	let _ = changed;
	if !handled_requests.is_empty() {
		lobby.joins.retain(|request| !handled_requests.contains(&request.request_id));
	}
	if start {
		lobby.handle.start_game(seed_from_clock());
	}
}

fn join_ui(
	ui: &mut egui::Ui,
	viewport: Viewport,
	join: &mut JoinScreen,
	back: &mut bool,
	join_now: &mut bool,
	platform: &Platform,
) {
	let [w, h] = viewport.content_size();
	let font = theme_font(w);
	let small = (font * 0.85).max(10.0);
	let title_size = (w * 0.04).clamp(24.0, 40.0);
	let compact = h < 520.0;
	egui::CentralPanel::default()
	. frame(viewport.screen_frame())
	. show(ui, |ui| {
		egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
			ui.vertical_centered(|ui| {
				ui.add_space(if compact { 6.0 } else { (h * 0.08).max(12.0) });
				ui.label(RichText::new("Join a game").size(title_size).strong().color(c32(GOLD)));
				ui.add_space(if compact { 8.0 } else { 14.0 });
				egui::Frame::new()
				. fill(Color32::from_rgba_unmultiplied(12, 16, 26, 236))
				. stroke(egui::Stroke::new(1.0, c32(GOLD_SOFT)))
				. corner_radius(egui::CornerRadius::same(18))
				. inner_margin(egui::Margin::same(if compact { 10 } else { 22 }))
				. show(ui, |ui| {
					let width = viewport.fit_width((w * 0.46).clamp(290.0, 520.0), 24.0);
					ui.set_width(width);
					ui.vertical(|ui| {
						ui
						. label(
							RichText::new("Paste the invite code the host sent you.")
							. size(font)
							. color(c32(CREAM)),
						);
						let input_height = viewport.touch_height((font * 1.9).max(26.0));
						ui
						. add_sized(
							[width, input_height],
							egui::TextEdit::singleline(&mut join.invite)
							. desired_width(width)
							. font(egui::FontId::monospace(font)),
						);
						ui.label(RichText::new("It starts with  kessel2:  and is a long string of letters, digits and dashes. Paste it exactly as copied.").size(small).color(c32(TEXT_DIM)));
						if platform.has_native_clipboard() {
							ui.add_space(6.0);
							let height = viewport.touch_height((font * 2.2).max(30.0));
							if (
								ui
								. add(
									egui::Button::new(
										RichText::new("Paste invite from clipboard").size(font),
									)
									. min_size(egui::vec2(width, height)),
								)
								. clicked()
							) {
								match platform.paste_text() {
									Some(text) if !text.trim().is_empty() => {
										join.invite = text.trim().to_string();
										join.error = None;
									}
									_ => {
										join.error = Some("Clipboard is empty or unavailable.".to_string());
									}
								}
							}
						}
						ui.add_space(8.0);
						if let Some(error) = join.error.as_ref() {
							ui.label(RichText::new(error).size(font).color(c32(DANGER)));
							ui.add_space(4.0);
						}
						let height = viewport.touch_height((font * 2.7).max(32.0));
						let busy = join.client.is_some();
						let can_join = !busy && !join.invite.trim().is_empty();
						if (
							ui
							. add_enabled(
								can_join,
								egui::Button::new(RichText::new("Join").size(font * 1.05).strong())
								. min_size(egui::vec2(width, height)),
							)
							. clicked()
						) {
							*join_now = true;
						}
						if busy {
							ui.horizontal_wrapped(|ui| {
								ui.spinner();
								ui
								. label(
									RichText::new("Contacting the host... waiting for them to admit you.")
									. size(font)
									. color(c32(TEXT_DIM)),
								);
							});
						}
						ui.add_space(6.0);
						if (
							ui
							. add(
								egui::Button::new(RichText::new("Back").size(font))
								. min_size(egui::vec2(width, height)),
							)
							. clicked()
						) {
							*back = true;
						}
					});
				});
			});
		});
	});
}

fn client_lobby_ui(ui: &mut egui::Ui, viewport: Viewport, lobby: &mut ClientLobby, leave: &mut bool) {
	let [w, h] = viewport.content_size();
	let font = theme_font(w);
	let small = (font * 0.85).max(10.0);
	let title_size = (w * 0.04).clamp(24.0, 40.0);
	let compact = h < 520.0;
	egui::CentralPanel::default()
	. frame(viewport.screen_frame())
	. show(ui, |ui| {
		egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
			ui.vertical_centered(|ui| {
				ui.add_space(if compact { 6.0 } else { (h * 0.08).max(12.0) });
				ui.label(RichText::new("Waiting for the host").size(title_size).strong().color(c32(GOLD)));
				ui.add_space(if compact { 8.0 } else { 14.0 });
				egui::Frame::new()
				. fill(Color32::from_rgba_unmultiplied(12, 16, 26, 236))
				. stroke(egui::Stroke::new(1.0, c32(GOLD_SOFT)))
				. corner_radius(egui::CornerRadius::same(18))
				. inner_margin(egui::Margin::same(if compact { 10 } else { 22 }))
				. show(ui, |ui| {
					let width = viewport.fit_width((w * 0.46).clamp(280.0, 520.0), 24.0);
					ui.set_width(width);
					ui.vertical(|ui| {
						if let Some(state) = lobby.lobby.as_ref() {
							ui.label(RichText::new(format!(
								"You were admitted by {}. The game starts as soon as the host presses Start Game.",
								state.host_name,
							)).size(font).color(c32(CREAM)));
							ui.add_space(8.0);
							for (index, seat) in state.seats.iter().enumerate() {
								let (kind_text, color) = match seat.kind {
									SeatKind::Human => (
										if seat.connected {
										"ready".to_string()
									} else {
										"offline".to_string()
									},
										if seat.connected { GOOD } else { DANGER },
									),
									SeatKind::Bot => ("bot".to_string(), TEXT_DIM),
									SeatKind::Open => ("open seat".to_string(), GOLD),
								};
								ui.label(RichText::new(format!(
									"Seat {}: {} ({})",
									index + 1,
									if seat.name.is_empty() {
										"empty".to_string()
									} else {
										seat.name.clone()
									},
									kind_text,
								)).size(font).color(c32(color)));
							}
						} else {
							ui.horizontal_wrapped(|ui| {
								ui.spinner();
								ui
								. label(
									RichText::new("Admitted! Receiving the lobby...")
									. size(font)
									. color(c32(TEXT_DIM)),
								);
							});
						}
						ui.add_space(10.0);
						if let Some(status) = lobby.status.as_ref() {
							ui.label(RichText::new(status).size(font).color(c32(DANGER)));
							ui.add_space(6.0);
						}
						ui.label(RichText::new("If you lose connection, the app reconnects to the same seat automatically while the host keeps the table open.").size(small).color(c32(TEXT_DIM)));
						ui.add_space(12.0);
						let height = viewport.touch_height((font * 2.7).max(32.0));
						if (
							ui
							. add(
								egui::Button::new(RichText::new("Leave table").size(font))
								. min_size(egui::vec2(width, height)),
							)
							. clicked()
						) {
							*leave = true;
						}
					});
				});
			});
		});
	});
}

// ---- persistence -----------------------------------------------------------------

fn load_or_create_identity(dir: &Path) -> Result<SecretKey> {
	std::fs::create_dir_all(dir).context("create data directory")?;
	let path = dir.join("identity.key");
	if path.exists() {
		let bytes = std::fs::read(&path).context("read identity")?;
		let array: [u8; 32] = (
			bytes.as_slice().try_into().map_err(|_| anyhow::anyhow!("identity file is corrupt"))?
		);
		Ok(SecretKey::from_bytes(&array))
	} else {
		let key = SecretKey::generate();
		std::fs::write(&path, key.to_bytes()).context("write identity")?;
		Ok(key)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn prefs_parse_card_style_and_keep_old_name_only_files() {
		assert_eq!(parse_prefs("Alice\n"), ("Alice".to_string(), CardStyle::Reference));
		assert_eq!(
			parse_prefs("Bob\ncards=legible\n"),
			("Bob".to_string(), CardStyle::Legible),
		);
		assert_eq!(
			parse_prefs("  Carol  \ncards=reference\n"),
			("Carol".to_string(), CardStyle::Reference),
		);
		assert_eq!(
			parse_prefs("Dan\ncards=unknown\n"),
			("Dan".to_string(), CardStyle::Reference),
		);
	}
}


