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
use kessel_render::ScaledTarget;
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
#[cfg(not(target_os = "android"))]
use winit::window::Icon;

use crate::art::*;
use crate::outline;
use crate::platform::Platform;
use crate::platform::QrScanResult;
use crate::qr::QrMatrix;
use crate::session::TableSession;
use crate::session::seed_from_clock;
use crate::session::seats_from_lobby;
use crate::table::SceneOut;
use crate::table::TableBackContext;
use crate::table::TableScreen;
use crate::ui;
use crate::ui::Viewport;

const SOLO_BOT_DELAY_MS: u64 = 600;
const HOST_BOT_DELAY_MS: u64 = 700;
const ANDROID_MIN_RENDER_SCALE: f32 = 0.5;
const ANDROID_RENDER_SCALE_STEP: f32 = 0.1;
const ANDROID_SLOW_FRAME_SECONDS: f32 = 0.0178;
const SCREEN_FADE_SECONDS: f32 = 0.20;
const SCREEN_SLIDE_FRACTION: f32 = 0.32;
const SCREEN_ZOOM: f32 = 0.08;

#[repr(usize)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BackContext {
	MainMenu = 0,
	SoloSetup = 1,
	HostSetup = 2,
	Join = 3,
	ClientLobby = 4,
	HostLobby = 5,
	TableLeaveConfirm = 6,
	TableTokenPanel = 7,
	TableRules = 8,
	TableDefault = 9,
}

impl BackContext {
	fn from_index(index: usize) -> Option<BackContext> {
		match index {
			0 => Some(BackContext::MainMenu),
			1 => Some(BackContext::SoloSetup),
			2 => Some(BackContext::HostSetup),
			3 => Some(BackContext::Join),
			4 => Some(BackContext::ClientLobby),
			5 => Some(BackContext::HostLobby),
			6 => Some(BackContext::TableLeaveConfirm),
			7 => Some(BackContext::TableTokenPanel),
			8 => Some(BackContext::TableRules),
			9 => Some(BackContext::TableDefault),
			_ => None,
		}
	}

	fn enabled(self) -> bool {
		self != BackContext::MainMenu
	}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScreenFinish {
	None,
	ToMenu,
}

#[derive(Clone, Copy, Debug)]
enum ScreenMotion {
	Timer { from: f32, to: f32, started: Instant, duration: f32 },
	Predictive,
}

#[derive(Clone, Copy, Debug)]
struct ScreenTransition {
	progress: f32,
	predictive_start: f32,
	motion: ScreenMotion,
	finish: ScreenFinish,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ForegroundMotion {
	alpha: f32,
	offset_x: f32,
	scale: f32,
}

impl ForegroundMotion {
	fn rest() -> ForegroundMotion {
		ForegroundMotion { alpha: 1.0, offset_x: 0.0, scale: 1.0 }
	}

	fn transform(self, viewport: Viewport) -> egui::emath::TSTransform {
		let center = viewport.content_rect().center();
		let translation = center.to_vec2() * (1.0 - self.scale) + egui::vec2(self.offset_x, 0.0);
		egui::emath::TSTransform::new(translation, self.scale)
	}
}

#[derive(Default)]
struct ScreenEvents {
	next_screen: Option<Screen>,
	back: bool,
	toast: Option<String>,
	start_solo: Option<SetupState>,
	start_host: Option<SetupState>,
	join_now: bool,
}

#[derive(Clone, Copy, Debug)]
struct ActiveBackGesture {
	progress: f32,
}

pub struct App {
	runtime: tokio::runtime::Runtime,
	identity: SecretKey,
	display_name: String,
	prefs: Option<PathBuf>,
	prefs_dirty: bool,
	card_style: CardStyle,
	platform: Platform,
	gfx: Option<Gfx>,
	background: Option<BackgroundCache>,
	background_kind: u8,
	screen: Screen,
	screen_transition: Option<ScreenTransition>,
	screen_from: Option<Screen>,
	back_gesture: Option<ActiveBackGesture>,
	last_back_gesture_seq: u64,
	last_back_config: Option<(usize, bool)>,
	toast: Option<(String, Instant)>,
	started: Instant,
	fps_log: bool,
	fps_frames: u32,
	fps_elapsed: f32,
	fps_acquire_elapsed: f32,
	fps_ui_elapsed: f32,
	fps_submit_elapsed: f32,
	fps_present_elapsed: f32,
	fps_last: Instant,
	next_frame: Instant,
	scale_cooldown: u32,
	slow_windows: u32,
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
	qr_visible: bool,
	qr_cache: Option<QrCache>,
}

struct QrCache {
	invite: String,
	matrix: QrMatrix,
	texture: egui::TextureHandle,
	png: Option<Vec<u8>>,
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
	scan_pending: bool,
}

struct ClientLobby {
	handle: ClientHandle,
	lobby: Option<LobbyState>,
	invite: String,
	status: Option<String>,
}

type BackgroundKey = (u8, [u32; 2], [u32; 2], [u32; 4]);

struct BackgroundCache {
	target: ScaledTarget,
	scene: SceneRenderer,
	key: BackgroundKey,
	size: [u32; 2],
}

struct Gfx {
	window: Arc<Window>,
	surface: wgpu::Surface<'static>,
	device: wgpu::Device,
	queue: wgpu::Queue,
	config: wgpu::SurfaceConfiguration,
	render_scale: f32,
	offscreen: Option<ScaledTarget>,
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
		#[cfg(not(target_os = "android"))]
		if let Some(icon) = load_window_icon() {
			window.set_window_icon(Some(icon));
		}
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
		let adapter_info = adapter.get_info();
		let adapter_name = adapter_info.name.to_ascii_lowercase();
		let software_name = (
			adapter_name.contains("swiftshader")
			|| adapter_name.contains("emulator")
			|| adapter_name.contains("llvmpipe")
			|| adapter_name.contains("software")
		);
		let software_renderer = (
			matches!(adapter_info.device_type, wgpu::DeviceType::Cpu) || software_name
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
		let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
			wgpu::PresentMode::Fifo
		} else {
			wgpu::PresentMode::AutoVsync
		};
		let config = wgpu::SurfaceConfiguration {
			usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
			format,
			color_space: wgpu::SurfaceColorSpace::Auto,
			width: size.width.max(1),
			height: size.height.max(1),
			present_mode,
			alpha_mode: caps.alpha_modes[0],
			view_formats: Vec::new(),
			desired_maximum_frame_latency: 1,
		};
		surface.configure(&device, &config);
		let render_scale = if cfg!(target_os = "android") && software_renderer {
			ANDROID_MIN_RENDER_SCALE
		} else {
			1.0
		};
		let offscreen = create_scaled_target(&device, format, config.width, config.height, render_scale);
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
		Ok(Gfx {
			window,
			surface,
			device,
			queue,
			config,
			render_scale,
			offscreen,
			scene,
			egui_ctx,
			egui_state,
			egui_renderer,
		})
	}

	fn resize(&mut self, size: PhysicalSize<u32>) {
		if size.width == 0 || size.height == 0 {
			return;
		}
		self.config.width = size.width;
		self.config.height = size.height;
		self.surface.configure(&self.device, &self.config);
		if let Some(target) = &mut self.offscreen {
			let [width, height] = scaled_size(size.width, size.height, self.render_scale);
			target.resize(&self.device, self.config.format, width, height);
		}
	}

	fn set_render_scale(&mut self, scale: f32) {
		let scale = scale.clamp(ANDROID_MIN_RENDER_SCALE, 1.0);
		if (scale - self.render_scale).abs() < 0.001 {
			return;
		}
		self.render_scale = scale;
		if scale >= 0.999 {
			self.offscreen = None;
			return;
		}
		let [width, height] = scaled_size(self.config.width, self.config.height, scale);
		if let Some(target) = &mut self.offscreen {
			target.resize(&self.device, self.config.format, width, height);
		} else {
			self.offscreen = Some(ScaledTarget::new(&self.device, self.config.format, width, height));
		}
	}
}

fn scaled_size(width: u32, height: u32, scale: f32) -> [u32; 2] {
	[
		((width.max(1) as f32) * scale).round().max(1.0) as u32,
		((height.max(1) as f32) * scale).round().max(1.0) as u32,
	]
}

fn create_scaled_target(
	device: &wgpu::Device,
	format: wgpu::TextureFormat,
	width: u32,
	height: u32,
	scale: f32,
) -> Option<ScaledTarget> {
	if scale >= 0.999 {
		return None;
	}
	let [scaled_width, scaled_height] = scaled_size(width, height, scale);
	Some(ScaledTarget::new(device, format, scaled_width, scaled_height))
}

fn logical_size_from_screen_rect(rect: Option<egui::Rect>, window_px: [f32; 2], scale: f32) -> [f32; 2] {
	match rect {
		Some(rect) if rect.width() > 0.0 && rect.height() > 0.0 => {
			[rect.width(), rect.height()]
		}
		_ => {
			let scale = scale.max(0.1);
			[window_px[0] / scale, window_px[1] / scale]
		}
	}
}

#[cfg(not(target_os = "android"))]
fn load_window_icon() -> Option<Icon> {
	const BYTES: &[u8] = include_bytes!("../../../assets/icons/desktop/icon-128.png");
	let decoder = png::Decoder::new(std::io::Cursor::new(BYTES));
	let mut reader = decoder.read_info().ok()?;
	let mut buffer = vec![0u8; reader.output_buffer_size()?];
	let info = reader.next_frame(&mut buffer).ok()?;
	if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
		return None;
	}
	let bytes = buffer.get(..info.buffer_size())?.to_vec();
	Icon::from_rgba(bytes, info.width, info.height).ok()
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
		let fps_marker = directory.as_ref().map(|dir| dir.join("fpslog").is_file()).unwrap_or(false);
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
			background: None,
			background_kind: 1,
			screen: Screen::Menu,
			screen_transition: None,
			screen_from: None,
			back_gesture: None,
			last_back_gesture_seq: 0,
			last_back_config: None,
			toast: prefs_error.map(|text| (text, Instant::now())),
			started: Instant::now(),
			fps_log: std::env::var_os("KESSEL_FPS_LOG").is_some() || fps_marker,
			fps_frames: 0,
			fps_elapsed: 0.0,
			fps_acquire_elapsed: 0.0,
			fps_ui_elapsed: 0.0,
			fps_submit_elapsed: 0.0,
			fps_present_elapsed: 0.0,
			fps_last: Instant::now(),
			next_frame: Instant::now(),
			scale_cooldown: 1,
			slow_windows: 0,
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
			bot_delay_ms: HOST_BOT_DELAY_MS,
		};
		let handle = spawn_host(
			self.runtime.handle(),
			self.identity.clone(),
			self.display_name.clone(),
			settings,
		);
		let previous = std::mem::replace(
			&mut self.screen,
			Screen::HostLobby(HostLobby {
				handle,
				lobby: None,
				joins: Vec::new(),
				qr_visible: false,
				qr_cache: None,
			}),
		);
		self.begin_screen_open(previous);
	}

	fn start_solo(&mut self, setup: SetupState) {
		self.save_name_if_dirty();
		let config = GameConfig {
			seats: setup.seats,
			starting_chips: setup.chips,
			early_reveal_on_all_stand: setup.early_reveal,
		};
		match TableSession::solo(config, seed_from_clock(), SOLO_BOT_DELAY_MS) {
			Some(session) => {
				self.screen_transition = None;
				self.screen_from = None;
				self.screen = Screen::Table(TableScreen::new(session));
			}
			None => self.show_toast("Could not start a game with those settings."),
		}
	}

	fn handle_back(&mut self, event_loop: &ActiveEventLoop) {
		if matches!(self.screen, Screen::Menu) {
			if !self.platform.move_task_to_back() {
				self.shutdown_sessions();
				self.save_name_if_dirty();
				event_loop.exit();
			}
		} else if let Screen::Table(table) = &mut self.screen {
			table.handle_back();
		} else {
			self.begin_screen_close();
		}
	}

	fn transition_progress(&self) -> f32 {
		self.screen_transition.map(|transition| transition.progress).unwrap_or(1.0)
	}

	fn begin_screen_open(&mut self, previous: Screen) {
		if matches!(self.screen, Screen::Menu | Screen::Table(_)) {
			self.screen_transition = None;
			self.screen_from = None;
			return;
		}
		self.screen_from = Some(previous);
		self.screen_transition = Some(ScreenTransition {
			progress: 0.0,
			predictive_start: 0.0,
			motion: ScreenMotion::Timer {
				from: 0.0,
				to: 1.0,
				started: Instant::now(),
				duration: SCREEN_FADE_SECONDS,
			},
			finish: ScreenFinish::None,
		});
	}

	fn set_screen_from_menu(&mut self) {
		if !matches!(self.screen_from, Some(Screen::Menu)) {
			self.screen_from = Some(Screen::Menu);
		}
	}

	fn begin_screen_close(&mut self) {
		if matches!(self.screen, Screen::Menu | Screen::Table(_)) {
			return;
		}
		self.back_gesture = None;
		let progress = self.transition_progress().clamp(0.0, 1.0);
		if progress <= 0.001 {
			self.finish_screen_to_menu();
			return;
		}
		self.set_screen_from_menu();
		let duration = (SCREEN_FADE_SECONDS * progress.max(0.25)).max(0.06);
		self.screen_transition = Some(ScreenTransition {
			progress,
			predictive_start: progress,
			motion: ScreenMotion::Timer {
				from: progress,
				to: 0.0,
				started: Instant::now(),
				duration,
			},
			finish: ScreenFinish::ToMenu,
		});
	}

	fn finish_screen_to_menu(&mut self) {
		self.screen_transition = None;
		self.screen_from = None;
		self.back_gesture = None;
		self.shutdown_sessions();
		self.screen = Screen::Menu;
	}

	fn advance_screen_transition(&mut self, now: Instant) {
		let Some(transition) = self.screen_transition else {
			return;
		};
		let ScreenMotion::Timer {
			from,
			to,
			started,
			duration,
		} = transition.motion else {
			return;
		};
		let elapsed = now.duration_since(started).as_secs_f32() / duration.max(0.001);
		if elapsed >= 1.0 {
			match transition.finish {
				ScreenFinish::ToMenu => self.finish_screen_to_menu(),
				ScreenFinish::None => {
					self.screen_transition = None;
					self.screen_from = None;
				}
			}
			return;
		}
		if let Some(transition) = self.screen_transition.as_mut() {
			transition.progress = from + (to - from) * elapsed;
		}
	}

	fn back_context(&self) -> BackContext {
		match &self.screen {
			Screen::Menu => BackContext::MainMenu,
			Screen::SoloSetup(_) => BackContext::SoloSetup,
			Screen::HostSetup(_) => BackContext::HostSetup,
			Screen::Join(_) => BackContext::Join,
			Screen::ClientLobby(_) => BackContext::ClientLobby,
			Screen::HostLobby(_) => BackContext::HostLobby,
			Screen::Table(table) => match table.back_context() {
				TableBackContext::LeaveConfirm => BackContext::TableLeaveConfirm,
				TableBackContext::TokenPanel => BackContext::TableTokenPanel,
				TableBackContext::Rules => BackContext::TableRules,
				TableBackContext::Default => BackContext::TableDefault,
			},
		}
	}

	fn sync_back_platform(&mut self) {
		let context = self.back_context();
		let key = (context as usize, context.enabled());
		if self.last_back_config != Some(key) {
			self.platform.configure_back(key.0, key.1);
			self.last_back_config = Some(key);
		}
	}

	fn process_back_gesture(&mut self, now: Instant) {
		let Some(snapshot) = self.platform.back_gesture() else {
			return;
		};
		if snapshot.seq == 0 {
			return;
		}
		if snapshot.seq != self.last_back_gesture_seq {
			self.last_back_gesture_seq = snapshot.seq;
			match snapshot.phase {
				1 => self.begin_predictive_back(snapshot.context, snapshot.progress, snapshot.seq),
				2 => self.invoke_predictive_back(now),
				3 => self.cancel_predictive_back(now),
				_ => {}
			}
			return;
		}
		if snapshot.phase == 1 {
			if let Some(gesture) = self.back_gesture.as_mut() {
				gesture.progress = snapshot.progress.clamp(0.0, 1.0);
				let progress = gesture.progress;
				self.apply_predictive_progress(progress);
			}
		}
	}

	fn begin_predictive_back(&mut self, context_index: usize, progress: f32, seq: u64) {
		let context = BackContext::from_index(context_index).unwrap_or_else(|| self.back_context());
		if context == BackContext::MainMenu {
			return;
		}
		let progress = progress.clamp(0.0, 1.0);
		let _ = seq;
		self.back_gesture = Some(ActiveBackGesture { progress });
		if matches!(self.screen, Screen::Table(_)) {
			let table_context = match context {
				BackContext::TableLeaveConfirm => Some(TableBackContext::LeaveConfirm),
				BackContext::TableTokenPanel => Some(TableBackContext::TokenPanel),
				BackContext::TableRules => Some(TableBackContext::Rules),
				BackContext::TableDefault => Some(TableBackContext::Default),
				_ => None,
			};
			let Some(table_context) = table_context else {
				return;
			};
			if let Screen::Table(table) = &mut self.screen {
				table.predictive_back_started(table_context, progress);
			}
			return;
		}
		if matches!(self.screen, Screen::Menu) {
			return;
		}
		let start = self.transition_progress().clamp(0.0, 1.0);
		self.set_screen_from_menu();
		self.screen_transition = Some(ScreenTransition {
			progress: start * (1.0 - progress),
			predictive_start: start,
			motion: ScreenMotion::Predictive,
			finish: ScreenFinish::None,
		});
	}

	fn process_qr_scan(&mut self) {
		let Screen::Join(join) = &mut self.screen else {
			return;
		};
		if !join.scan_pending {
			return;
		}
		let Some(result) = self.platform.take_qr_scan_result() else {
			return;
		};
		join.scan_pending = false;
		if apply_qr_scan_result(join, result) {
			self.toast = Some(("Invite scanned.".to_string(), Instant::now()));
		}
	}

	fn apply_predictive_progress(&mut self, progress: f32) {
		if let Screen::Table(table) = &mut self.screen {
			table.predictive_back_progress(progress);
			return;
		}
		if let Some(transition) = self.screen_transition.as_mut() {
			if matches!(transition.motion, ScreenMotion::Predictive) {
				transition.progress = transition.predictive_start * (1.0 - progress);
			}
		}
	}

	fn cancel_predictive_back(&mut self, now: Instant) {
		self.back_gesture = None;
		if let Screen::Table(table) = &mut self.screen {
			table.predictive_back_cancelled();
			return;
		}
		if matches!(self.screen, Screen::Menu) {
			return;
		}
		let progress = self.transition_progress().clamp(0.0, 1.0);
		if progress >= 0.999 {
			self.screen_transition = None;
			self.screen_from = None;
			return;
		}
		let duration = (SCREEN_FADE_SECONDS * (1.0 - progress).max(0.25)).max(0.06);
		self.screen_transition = Some(ScreenTransition {
			progress,
			predictive_start: progress,
			motion: ScreenMotion::Timer {
				from: progress,
				to: 1.0,
				started: now,
				duration,
			},
			finish: ScreenFinish::None,
		});
	}

	fn invoke_predictive_back(&mut self, now: Instant) {
		let Some(gesture) = self.back_gesture.take() else {
			self.commit_discrete_back();
			return;
		};
		if matches!(self.screen, Screen::Table(_)) {
			if let Screen::Table(table) = &mut self.screen {
				table.predictive_back_invoked();
			}
			return;
		}
		if matches!(self.screen, Screen::Menu) {
			return;
		}
		let _ = gesture;
		let progress = self.transition_progress().clamp(0.0, 1.0);
		if progress <= 0.001 {
			self.finish_screen_to_menu();
			return;
		}
		self.set_screen_from_menu();
		let duration = (SCREEN_FADE_SECONDS * progress.max(0.25)).max(0.06);
		self.screen_transition = Some(ScreenTransition {
			progress,
			predictive_start: progress,
			motion: ScreenMotion::Timer {
				from: progress,
				to: 0.0,
				started: now,
				duration,
			},
			finish: ScreenFinish::ToMenu,
		});
	}

	fn commit_discrete_back(&mut self) {
		if let Screen::Table(table) = &mut self.screen {
			table.handle_back();
		} else if !matches!(self.screen, Screen::Menu) {
			self.begin_screen_close();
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
		let closing_to_menu = matches!(
			self.screen_transition,
			Some(ScreenTransition { finish: ScreenFinish::ToMenu, .. })
		);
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
		if !closing_to_menu && matches!(self.screen, Screen::HostLobby(_)) {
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
						self.screen_transition = None;
						self.screen_from = None;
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
		if !closing_to_menu && matches!(self.screen, Screen::Join(_)) {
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
								let invite = join.invite.clone();
								let previous = Screen::Join(join);
								self.screen = Screen::ClientLobby(ClientLobby {
									handle,
									lobby: Some(state),
									invite,
									status: None,
								});
								self.begin_screen_open(previous);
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
		if !closing_to_menu && matches!(self.screen, Screen::ClientLobby(_)) {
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
						self.screen_transition = None;
						self.screen_from = None;
						self.screen = Screen::Table(TableScreen::new(TableSession::client(
							view,
							seats,
							lobby.handle,
						)));
						return;
					}
					ClientEvent::Rejected(reason) | ClientEvent::Lost(reason) => {
						self.show_toast(reason.clone());
						let invite = lobby.invite.clone();
						let previous = Screen::ClientLobby(lobby);
						self.screen = Screen::Join(JoinScreen {
							invite,
							client: None,
							error: Some(reason),
							scan_pending: false,
						});
						self.begin_screen_open(previous);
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

	fn sync_window_size(&mut self) {
		let Some(gfx) = self.gfx.as_mut() else {
			return;
		};
		let size = gfx.window.inner_size();
		if size.width == 0 || size.height == 0 {
			return;
		}
		if size.width != gfx.config.width || size.height != gfx.config.height {
			gfx.resize(size);
		}
	}

	fn frame(&mut self) {
		let frame_start = Instant::now();
		self.pump();
		self.sync_window_size();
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
		let acquire_done = Instant::now();
		let (logical_size, insets, raw_input, egui_ctx) = {
			let Some(gfx) = self.gfx.as_mut() else {
				return;
			};
			let window_px = [gfx.config.width as f32, gfx.config.height as f32];
			let raw_input = gfx.egui_state.take_egui_input(&gfx.window);
			let scale = gfx.window.scale_factor() as f32;
			let logical_size = logical_size_from_screen_rect(raw_input.screen_rect, window_px, scale);
			let ppp = (window_px[0] / logical_size[0].max(1.0)).max(0.1);
			let insets = self.platform.insets(window_px, ppp);
			(logical_size, insets, raw_input, gfx.egui_ctx.clone())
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
		let window_ppp = full_output.pixels_per_point;
		gfx.egui_state.handle_platform_output(&gfx.window, full_output.platform_output);
		let primitives = egui_ctx.tessellate(full_output.shapes, window_ppp);
		for (id, deltas) in &full_output.textures_delta.set {
			for delta in deltas {
				gfx.egui_renderer.update_texture(&gfx.device, &gfx.queue, *id, delta);
			}
		}
		let ui_done = Instant::now();
		let surface_view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
		let mut encoder = (
			gfx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("kessel frame") })
		);
		// Linear clear colour matching the background felt.
		let clear = wgpu::Color { r: 0.0024, g: 0.0027, b: 0.0046, a: 1.0 };
		let (target_width, target_height, target_scale) = if let Some(target) = gfx.offscreen.as_ref() {
			let [width, height] = target.size();
			(width, height, width as f32 / gfx.config.width.max(1) as f32)
		} else {
			(gfx.config.width, gfx.config.height, 1.0)
		};
		let render_ppp = window_ppp * target_scale;
		let screen_descriptor = egui_wgpu::ScreenDescriptor {
			size_in_pixels: [target_width, target_height],
			pixels_per_point: render_ppp,
		};
		let background_key: BackgroundKey = (
			self.background_kind,
			[target_width, target_height],
			[logical_size[0].to_bits(), logical_size[1].to_bits()],
			[
				viewport.insets.left.to_bits(),
				viewport.insets.top.to_bits(),
				viewport.insets.right.to_bits(),
				viewport.insets.bottom.to_bits(),
			],
		);
		let rebuild_background = match &self.background {
			Some(cache) => cache.key != background_key || cache.size != [target_width, target_height],
			None => true,
		};
		if rebuild_background {
			self.background = Some(BackgroundCache {
				target: ScaledTarget::new(&gfx.device, gfx.config.format, target_width, target_height),
				scene: SceneRenderer::new(&gfx.device, gfx.config.format),
				key: background_key,
				size: [target_width, target_height],
			});
			let BackgroundCache { target, scene, .. } = self.background.as_mut().unwrap();
			let background_view = target.view();
			let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
				label: Some("kessel background pass"),
				color_attachments: &[Some(wgpu::RenderPassColorAttachment {
					view: background_view,
					resolve_target: None,
					ops: wgpu::Operations {
						load: wgpu::LoadOp::Clear(clear),
						store: wgpu::StoreOp::Store,
					},
					depth_slice: None,
				})],
				depth_stencil_attachment: None,
				timestamp_writes: None,
				occlusion_query_set: None,
				multiview_mask: None,
			});
			if !out.background.is_empty() {
				scene.draw(
					&gfx.device,
					&gfx.queue,
					&mut pass,
					&out.background,
					logical_size,
					render_ppp,
				);
			}
		}
		let offscreen_view = gfx.offscreen.as_ref().map(|target| target.view());
		let target_view = offscreen_view.unwrap_or(&surface_view);
		{
			let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
				label: Some("kessel scene pass"),
				color_attachments: &[Some(wgpu::RenderPassColorAttachment {
					view: target_view,
					resolve_target: None,
					ops: wgpu::Operations {
						load: wgpu::LoadOp::Clear(clear),
						store: wgpu::StoreOp::Store,
					},
					depth_slice: None,
				})],
				depth_stencil_attachment: None,
				timestamp_writes: None,
				occlusion_query_set: None,
				multiview_mask: None,
			});
			if let Some(cache) = self.background.as_ref() {
				cache.target.draw(&mut pass);
			}
			if !out.shapes.is_empty() {
				gfx.scene.draw(
					&gfx.device,
					&gfx.queue,
					&mut pass,
					&out.shapes,
					logical_size,
					render_ppp,
				);
			}
		}
		let user_buffers = gfx.egui_renderer.update_buffers(
			&gfx.device,
			&gfx.queue,
			&mut encoder,
			&primitives,
			&screen_descriptor,
		);
		{
			let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
				label: Some("kessel egui pass"),
				color_attachments: &[Some(wgpu::RenderPassColorAttachment {
					view: target_view,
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
		if let Some(target) = gfx.offscreen.as_ref() {
			let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
				label: Some("kessel blit pass"),
				color_attachments: &[Some(wgpu::RenderPassColorAttachment {
					view: &surface_view,
					resolve_target: None,
					ops: wgpu::Operations {
						load: wgpu::LoadOp::Clear(clear),
						store: wgpu::StoreOp::Store,
					},
					depth_slice: None,
				})],
				depth_stencil_attachment: None,
				timestamp_writes: None,
				occlusion_query_set: None,
				multiview_mask: None,
			});
			let mut pass = pass.forget_lifetime();
			target.draw(&mut pass);
		}
		let mut buffers = user_buffers;
		buffers.push(encoder.finish());
		gfx.queue.submit(buffers);
		let submit_done = Instant::now();
		gfx.window.pre_present_notify();
		gfx.queue.present(frame);
		let present_time = submit_done.elapsed();
		let freed: Vec<egui::TextureId> = full_output.textures_delta.free.iter().copied().collect();
		for id in freed {
			gfx.egui_renderer.free_texture(&id);
		}
		full_output.textures_delta.clear();
		let now = Instant::now();
		self.fps_elapsed += now.duration_since(self.fps_last).as_secs_f32();
		self.fps_last = now;
		self.fps_frames += 1;
		self.fps_acquire_elapsed += acquire_done.duration_since(frame_start).as_secs_f32();
		self.fps_ui_elapsed += ui_done.duration_since(acquire_done).as_secs_f32();
		self.fps_submit_elapsed += submit_done.duration_since(ui_done).as_secs_f32();
		self.fps_present_elapsed += present_time.as_secs_f32();
		if self.fps_elapsed >= 1.0 {
			let frames = self.fps_frames as f32;
			if self.fps_log {
				let (window_w, window_h) = (gfx.config.width, gfx.config.height);
				eprintln!(
					"fps {:.1}  interval {:.2} ms  acq {:.2}  ui {:.2}  submit {:.2}  present {:.2}  ({}x{} -> {}x{} scale {:.2})",
					frames / self.fps_elapsed,
					self.fps_elapsed * 1000.0 / frames,
					self.fps_acquire_elapsed * 1000.0 / frames,
					self.fps_ui_elapsed * 1000.0 / frames,
					self.fps_submit_elapsed * 1000.0 / frames,
					self.fps_present_elapsed * 1000.0 / frames,
					window_w,
					window_h,
					target_width,
					target_height,
					target_scale,
				);
			}
			if cfg!(target_os = "android") {
				let interval = self.fps_elapsed / frames;
				if self.scale_cooldown > 0 {
					self.scale_cooldown -= 1;
				} else if (
					interval > ANDROID_SLOW_FRAME_SECONDS
					&& gfx.render_scale > ANDROID_MIN_RENDER_SCALE
				) {
					self.slow_windows += 1;
					if self.slow_windows >= 2 {
						let next_scale = (
							gfx.render_scale - ANDROID_RENDER_SCALE_STEP
						).max(ANDROID_MIN_RENDER_SCALE);
						gfx.set_render_scale(next_scale);
						self.slow_windows = 0;
						self.scale_cooldown = 1;
					}
				} else {
					self.slow_windows = 0;
				}
			}
			self.fps_frames = 0;
			self.fps_elapsed = 0.0;
			self.fps_acquire_elapsed = 0.0;
			self.fps_ui_elapsed = 0.0;
			self.fps_submit_elapsed = 0.0;
			self.fps_present_elapsed = 0.0;
		}
	}

	fn ui(&mut self, root: &mut egui::Ui, out: &mut SceneOut, viewport: Viewport) {
		self.pump();
		let ctx = root.ctx().clone();
		let now = Instant::now();
		self.advance_screen_transition(now);
		self.sync_back_platform();
		self.process_back_gesture(now);
		self.process_qr_scan();
		let [w, _] = viewport.content_size();

		// Menu-style backdrop for everything except the table.
		self.background_kind = if matches!(self.screen, Screen::Table(_)) { 2 } else { 1 };
		if self.background_kind == 1 {
			let [full_w, full_h] = viewport.size;
			menu_backdrop(out, full_w, full_h, now.duration_since(self.started).as_secs_f32());
		}

		let runtime_handle = self.runtime.handle().clone();
		let identity = self.identity.clone();
		let display_name = self.display_name.clone();
		let platform = self.platform.clone();
		let style_before = self.card_style;
		self.save_name_if_dirty();

		let mut events = ScreenEvents::default();
		if let Some(progress) = self.screen_transition.map(|transition| transition.progress) {
			let (older_motion, newer_motion) = foreground_motions(progress, viewport);
			if let Some(from) = self.screen_from.as_mut() {
				let mut base_name = self.display_name.clone();
				let mut base_dirty = false;
				let mut base_style = self.card_style;
				let _ = draw_screen_foreground(
					root,
					viewport,
					from,
					older_motion,
					&mut base_name,
					&mut base_dirty,
					&mut base_style,
					&platform,
					false,
				);
			}
			let _ = draw_screen_foreground(
				root,
				viewport,
				&mut self.screen,
				newer_motion,
				&mut self.display_name,
				&mut self.prefs_dirty,
				&mut self.card_style,
				&platform,
				false,
			);
		} else if matches!(self.screen, Screen::Table(_)) {
			if let Screen::Table(table) = &mut self.screen {
				table.render(&ctx, out, viewport, &mut self.card_style);
			}
		} else {
			events = draw_screen_foreground(
				root,
				viewport,
				&mut self.screen,
				ForegroundMotion::rest(),
				&mut self.display_name,
				&mut self.prefs_dirty,
				&mut self.card_style,
				&platform,
				true,
			);
		}

		if self.card_style != style_before {
			self.prefs_dirty = true;
		}
		self.save_name_if_dirty();
		if let Some(setup) = events.start_solo {
			self.start_solo(setup);
		} else if let Some(setup) = events.start_host {
			self.start_host(setup);
		} else if events.join_now {
			if let Screen::Join(join) = &mut self.screen {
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
		if let Some(screen) = events.next_screen {
			let previous = std::mem::replace(&mut self.screen, screen);
			self.begin_screen_open(previous);
		}
		if events.back {
			self.begin_screen_close();
		}
		if let Some(text) = events.toast {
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
				self.background = None;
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
		self.background = None;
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
		if cfg!(target_os = "android") {
			// Android FIFO presentation paces frames to the display refresh.
			if let Some(gfx) = &self.gfx {
				gfx.window.request_redraw();
				event_loop.set_control_flow(winit::event_loop::ControlFlow::Poll);
			} else {
				event_loop.set_control_flow(winit::event_loop::ControlFlow::Wait);
			}
			return;
		}
		let now = Instant::now();
		let period = Duration::from_micros(16_666);
		if now >= self.next_frame {
			self.next_frame += period;
			if self.next_frame <= now {
				self.next_frame = now + period;
			}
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

fn menu_backdrop(out: &mut SceneOut, w: f32, h: f32, seconds: f32) {
	out
	. background
	. push(Shape::ellipse([w * 0.5, h * 0.58], [w * 0.60, h * 0.68], FELT.with_alpha(0.55)));
	out
	. background
	. push(Shape::ellipse([w * 0.5, h * 0.58], [w * 0.48, h * 0.52], FELT_LIGHT.with_alpha(0.22)));
	for index in 0..30 {
		let x = ((index as f32 * 0.618_034 + 0.11) % 1.0) * w;
		let y = ((index as f32 * 0.377_1 + 0.07) % 1.0) * h;
		let twinkle = 0.22 + 0.22 * (seconds * (0.35 + (index % 5) as f32 * 0.11) + index as f32).sin();
		out
		. shapes
		. push(Shape::circle([x, y], 1.2 + (index % 3) as f32 * 0.6, GOLD.with_alpha(twinkle)));
	}
}

fn theme_font(w: f32) -> f32 {
	(w / 80.0).clamp(11.5, 16.0)
}

fn touch_ui() -> bool {
	cfg!(target_os = "android") || std::env::var_os("KESSEL_TOUCH_UI").is_some()
}

fn apply_qr_scan_result(join: &mut JoinScreen, result: QrScanResult) -> bool {
	match result {
		QrScanResult::Scanned(text) => {
			let trimmed = text.trim();
			if kessel_net::parse_invite(trimmed).is_ok() {
				join.invite = trimmed.to_string();
				join.error = None;
				true
			} else {
				join.error = Some("That QR code is not a Kessel Sabacc invite.".to_string());
				false
			}
		}
		QrScanResult::Cancelled => false,
		QrScanResult::Error(message) => {
			join.error = Some(message);
			false
		}
	}
}

fn screen_layer(
	root: &mut egui::Ui,
	viewport: Viewport,
	alpha: f32,
	interactive: bool,
	add_contents: impl FnOnce(&mut egui::Ui),
) {
	let rect = viewport.content_rect();
	let clip = root.clip_rect().intersect(rect);
	root.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
		ui.set_clip_rect(clip);
		ui.multiply_opacity(alpha.clamp(0.0, 1.0));
		if interactive {
			add_contents(ui);
		} else {
			let old_alpha = ui.visuals().disabled_alpha;
			ui.visuals_mut().disabled_alpha = 1.0;
			ui.add_enabled_ui(false, add_contents);
			ui.visuals_mut().disabled_alpha = old_alpha;
		}
	});
}

fn foreground_motions(progress: f32, viewport: Viewport) -> (ForegroundMotion, ForegroundMotion) {
	let t = outline::smoothstep(progress.clamp(0.0, 1.0));
	let [w, _] = viewport.content_size();
	let slide = w * SCREEN_SLIDE_FRACTION;
	let older = ForegroundMotion {
		alpha: 1.0 - t,
		offset_x: -slide * t,
		scale: 1.0 + SCREEN_ZOOM * t,
	};
	let newer = ForegroundMotion {
		alpha: t,
		offset_x: slide * (1.0 - t),
		scale: 1.0 + SCREEN_ZOOM * (1.0 - t),
	};
	(older, newer)
}

fn draw_screen_foreground(
	ui: &mut egui::Ui,
	viewport: Viewport,
	screen: &mut Screen,
	motion: ForegroundMotion,
	display_name: &mut String,
	prefs_dirty: &mut bool,
	card_style: &mut CardStyle,
	platform: &Platform,
	interactive: bool,
) -> ScreenEvents {
	if motion.alpha <= 0.001 {
		return ScreenEvents::default();
	}
	let transform = motion.transform(viewport);
	if transform == egui::emath::TSTransform::IDENTITY {
		render_menu_screen_ui(
			ui,
			viewport,
			screen,
			display_name,
			prefs_dirty,
			card_style,
			platform,
			motion.alpha,
			interactive,
		)
	} else {
		ui
		. with_visual_transform(transform, |ui| {
			render_menu_screen_ui(
				ui,
				viewport,
				screen,
				display_name,
				prefs_dirty,
				card_style,
				platform,
				motion.alpha,
				interactive,
			)
		})
		. inner
	}
}

fn render_menu_screen_ui(
	ui: &mut egui::Ui,
	viewport: Viewport,
	screen: &mut Screen,
	display_name: &mut String,
	prefs_dirty: &mut bool,
	card_style: &mut CardStyle,
	platform: &Platform,
	alpha: f32,
	interactive: bool,
) -> ScreenEvents {
	let mut events = ScreenEvents::default();
	match screen {
		Screen::Menu => {
			let mut go = None;
			menu_screen(
				ui,
				viewport,
				display_name,
				prefs_dirty,
				card_style,
				&mut go,
				alpha,
				interactive,
			);
			events.next_screen = go;
		}
		Screen::SoloSetup(setup) => {
			let mut start = false;
			let mut back = false;
			setup_screen(
				ui,
				viewport,
				setup,
				"Solo vs Bots",
				"Start Game",
				&mut start,
				&mut back,
				true,
				alpha,
				interactive,
			);
			if start {
				events.start_solo = Some(setup.clone());
			} else if back {
				events.back = true;
			}
		}
		Screen::HostSetup(setup) => {
			let mut start = false;
			let mut back = false;
			setup_screen(
				ui,
				viewport,
				setup,
				"Host Online Game",
				"Create Table",
				&mut start,
				&mut back,
				false,
				alpha,
				interactive,
			);
			if start {
				events.start_host = Some(setup.clone());
			} else if back {
				events.back = true;
			}
		}
		Screen::HostLobby(lobby) => {
			let mut leave = false;
			let mut toast = None;
			lobby_ui(
				ui,
				viewport,
				lobby,
				&mut leave,
				&mut toast,
				platform,
				alpha,
				interactive,
			);
			if leave {
				events.back = true;
			}
			events.toast = toast;
		}
		Screen::Join(join) => {
			let mut back = false;
			let mut join_now = false;
			join_ui(
				ui,
				viewport,
				join,
				&mut back,
				&mut join_now,
				platform,
				alpha,
				interactive,
			);
			if back {
				events.back = true;
			} else if join_now {
				events.join_now = true;
			}
		}
		Screen::ClientLobby(lobby) => {
			let mut leave = false;
			client_lobby_ui(ui, viewport, lobby, &mut leave, alpha, interactive);
			if leave {
				events.back = true;
			}
		}
		Screen::Table(_) => {}
	}
	events
}

fn menu_screen(
	ui: &mut egui::Ui,
	viewport: Viewport,
	display_name: &mut String,
	prefs_dirty: &mut bool,
	card_style: &mut CardStyle,
	go: &mut Option<Screen>,
	alpha: f32,
	interactive: bool,
) {
	let [w, h] = viewport.content_size();
	let compact = h < 520.0;
	let title_size = (w * 0.068).clamp(28.0, 64.0).min((h * 0.10).max(24.0));
	let font = theme_font(w);
	let small = (font * 0.85).max(10.0);
	screen_layer(ui, viewport, alpha, interactive, |ui| {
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
									JoinScreen {
										invite: String::new(),
										client: None,
										error: None,
										scan_pending: false,
									},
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
	alpha: f32,
	interactive: bool,
) {
	let [w, h] = viewport.content_size();
	let compact = h < 560.0;
	let font = theme_font(w);
	let small = (font * 0.85).max(10.0);
	let title_size = (w * 0.04).clamp(22.0, 40.0).min((h * 0.085).max(22.0));
	screen_layer(ui, viewport, alpha, interactive, |ui| {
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
						ui.label(
							RichText::new("16 shift tokens, pick 3, single use.")
							. size(small)
							. color(c32(TEXT_DIM)),
						);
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

fn ensure_qr_cache(cache: &mut Option<QrCache>, invite: &str, ctx: &EguiContext) -> bool {
	if cache.as_ref().is_some_and(|cache| cache.invite == invite) {
		return true;
	}
	let Some(matrix) = QrMatrix::encode(invite) else {
		return false;
	};
	let texture = ctx.load_texture(
		"kessel_invite_qr",
		matrix.to_color_image(),
		egui::TextureOptions::NEAREST,
	);
	*cache = Some(QrCache { invite: invite.to_string(), matrix, texture, png: None });
	true
}

fn lobby_ui(
	ui: &mut egui::Ui,
	viewport: Viewport,
	lobby: &mut HostLobby,
	leave: &mut bool,
	toast: &mut Option<String>,
	platform: &Platform,
	alpha: f32,
	interactive: bool,
) {
	let [w, h] = viewport.content_size();
	let font = theme_font(w);
	let small = (font * 0.85).max(10.0);
	let title_size = (w * 0.038).clamp(22.0, 38.0);
	let mut start = false;
	let mut changed = false;
	let mut handled_requests: Vec<u64> = Vec::new();
	let mut toggle_qr = false;
	let mut share_invite = false;
	let invite_for_qr = lobby.lobby.as_ref().map(|state| state.invite.clone());
	let mut qr_visible = lobby.qr_visible;
	if qr_visible {
		if let Some(invite) = invite_for_qr.as_deref() {
			if !ensure_qr_cache(&mut lobby.qr_cache, invite, ui.ctx()) {
				lobby.qr_visible = false;
				qr_visible = false;
				*toast = Some("Could not generate a QR code for this invite.".to_string());
			}
		} else {
			qr_visible = false;
		}
	}
	screen_layer(ui, viewport, alpha, interactive, |ui| {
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
						let qr_label = if qr_visible { "Hide QR code" } else { "Show QR code" };
						if ui.add(ui::button(qr_label, font, viewport)).clicked() {
							toggle_qr = true;
						}
						if (
							platform.has_native_share()
							&& ui.add(ui::button("Share invite", font, viewport)).clicked()
						) {
							share_invite = true;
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
					if qr_visible {
						if let Some(cache) = lobby.qr_cache.as_ref() {
							let side = viewport.fit_width((w * 0.34).clamp(180.0, 260.0), 48.0);
							let panel_side = side + 20.0;
							ui.add_space(10.0);
							ui.vertical_centered(|ui| {
								let (rect, _) = ui.allocate_exact_size(
									egui::vec2(panel_side, panel_side),
									egui::Sense::hover(),
								);
								ui
								. painter()
								. rect_filled(rect, egui::CornerRadius::same(10), Color32::WHITE);
								let image_rect = egui::Rect::from_center_size(
									rect.center(),
									egui::vec2(side, side),
								);
								ui.painter().image(
									cache.texture.id(),
									image_rect,
									egui::Rect::from_min_max(
										egui::pos2(0.0, 0.0),
										egui::pos2(1.0, 1.0),
									),
									Color32::WHITE,
								);
								ui.label(
									RichText::new("Scan with Join Game on Android.")
									. size(small)
									. color(c32(TEXT_DIM)),
								);
							});
						}
					}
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
	if toggle_qr {
		lobby.qr_visible = !lobby.qr_visible;
	}
	if share_invite {
		if let Some(invite) = lobby.lobby.as_ref().map(|state| state.invite.clone()) {
			if ensure_qr_cache(&mut lobby.qr_cache, &invite, ui.ctx()) {
				let png = lobby.qr_cache.as_mut().and_then(|cache| {
					if cache.png.is_none() {
						cache.png = cache.matrix.to_png(768);
					}
					cache.png.clone()
				});
				match png {
					Some(png) if platform.share_invite_image(&invite, &png) => {}
					Some(_) => *toast = Some("Could not open the share sheet.".to_string()),
					None => *toast = Some("Could not generate the QR code image.".to_string()),
				}
			} else {
				*toast = Some("Could not generate a QR code for this invite.".to_string());
			}
		}
	}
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
	alpha: f32,
	interactive: bool,
) {
	let [w, h] = viewport.content_size();
	let font = theme_font(w);
	let small = (font * 0.85).max(10.0);
	let title_size = (w * 0.04).clamp(24.0, 40.0);
	let compact = h < 520.0;
	screen_layer(ui, viewport, alpha, interactive, |ui| {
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
					let busy = join.client.is_some();
					if platform.has_camera_scanner() {
						ui.add_space(6.0);
						let height = viewport.touch_height((font * 2.2).max(32.0));
						if (
							ui
							. add_enabled(
								!busy && !join.scan_pending,
								egui::Button::new(
									RichText::new("Scan QR code with camera").size(font),
								)
								. min_size(egui::vec2(width, height)),
							)
							. clicked()
						) {
							if platform.start_qr_scan() {
								join.scan_pending = true;
								join.error = None;
							} else {
								join.error = Some("Camera scanner is unavailable.".to_string());
							}
						}
						if join.scan_pending {
							ui.horizontal_wrapped(|ui| {
								ui.spinner();
								ui
								. label(
									RichText::new("Waiting for the camera...")
									. size(small)
									. color(c32(TEXT_DIM)),
								);
							});
						}
					}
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
					let can_join = !busy && !join.scan_pending && !join.invite.trim().is_empty();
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

fn client_lobby_ui(
	ui: &mut egui::Ui,
	viewport: Viewport,
	lobby: &mut ClientLobby,
	leave: &mut bool,
	alpha: f32,
	interactive: bool,
) {
	let [w, h] = viewport.content_size();
	let font = theme_font(w);
	let small = (font * 0.85).max(10.0);
	let title_size = (w * 0.04).clamp(24.0, 40.0);
	let compact = h < 520.0;
	screen_layer(ui, viewport, alpha, interactive, |ui| {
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

	#[test]
	fn scaled_render_size_rounds_and_never_collapses() {
		assert_eq!(scaled_size(960, 2220, 0.5), [480, 1110]);
		assert_eq!(scaled_size(1280, 760, 1.0), [1280, 760]);
		assert_eq!(scaled_size(1, 1, 0.5), [1, 1]);
		assert_eq!(scaled_size(393, 807, 0.65), [255, 525]);
	}

	#[test]
	fn logical_size_uses_egui_screen_rect_before_context_ppp_updates() {
		let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(349.09, 807.27));
		assert_eq!(
			logical_size_from_screen_rect(Some(rect), [960.0, 2220.0], 2.75),
			[349.09, 807.27],
		);
		assert_eq!(
			logical_size_from_screen_rect(None, [960.0, 2220.0], 2.0),
			[480.0, 1110.0],
		);
	}
	#[test]
	fn back_context_indices_round_trip_and_only_menu_uses_system_back() {
		for index in 0..=9usize {
			let context = BackContext::from_index(index).expect("known context");
			assert_eq!(context as usize, index);
			assert_eq!(context.enabled(), index != 0);
		}
		assert!(BackContext::from_index(10).is_none());
	}

	#[test]
	fn qr_scan_result_validation_updates_join_fields() {
		let mut join = JoinScreen {
			invite: String::new(),
			client: None,
			error: None,
			scan_pending: true,
		};
		let invite = kessel_net::encode_invite(&iroh::EndpointAddr::new(SecretKey::generate().public()));
		assert!(apply_qr_scan_result(
			&mut join,
			QrScanResult::Scanned(format!("  {invite}\n")),
		));
		assert_eq!(join.invite, invite);
		assert_eq!(join.error, None);
		assert!(!apply_qr_scan_result(
			&mut join,
			QrScanResult::Scanned("https://example.com/not-an-invite".to_string()),
		));
		assert!(join.error.is_some());
		join.error = None;
		assert!(!apply_qr_scan_result(&mut join, QrScanResult::Cancelled));
		assert_eq!(join.error, None);
		assert!(!apply_qr_scan_result(
			&mut join,
			QrScanResult::Error("Camera permission is needed.".to_string()),
		));
		assert_eq!(join.error.as_deref(), Some("Camera permission is needed."));
	}

	#[test]
	fn foreground_transition_slides_fades_and_zooms_both_screens() {
		let viewport = Viewport::new([1280.0, 760.0], Default::default(), false);
		let (older, newer) = foreground_motions(0.0, viewport);
		assert_eq!(older, ForegroundMotion { alpha: 1.0, offset_x: 0.0, scale: 1.0 });
		assert_eq!(newer.alpha, 0.0);
		assert!(newer.offset_x > 0.0);
		assert!(newer.scale > 1.0);

		let (older, newer) = foreground_motions(1.0, viewport);
		assert_eq!(older.alpha, 0.0);
		assert!(older.offset_x < 0.0);
		assert!(older.scale > 1.0);
		assert_eq!(newer, ForegroundMotion { alpha: 1.0, offset_x: 0.0, scale: 1.0 });

		for progress in [0.1, 0.35, 0.5, 0.8] {
			let (older, newer) = foreground_motions(progress, viewport);
			assert!(older.alpha > 0.0 && older.alpha < 1.0);
			assert!(newer.alpha > 0.0 && newer.alpha < 1.0);
			assert!((older.alpha + newer.alpha - 1.0).abs() < 1e-5);
			assert!(older.offset_x < 0.0);
			assert!(newer.offset_x > 0.0);
			assert!(older.scale > 1.0 && newer.scale > 1.0);
		}

		let (early_old, early_new) = foreground_motions(0.2, viewport);
		let (late_old, late_new) = foreground_motions(0.8, viewport);
		assert!(early_old.alpha > late_old.alpha);
		assert!(early_old.offset_x > late_old.offset_x);
		assert!(early_old.scale < late_old.scale);
		assert!(early_new.alpha < late_new.alpha);
		assert!(early_new.offset_x > late_new.offset_x);
		assert!(early_new.scale > late_new.scale);
	}

}


