use std::f32::consts::PI;
use std::time::Duration;
use std::time::Instant;

use egui::Align2;
use egui::Color32;
use egui::Context;
use egui::RichText;
use kessel_core::Action;
use kessel_core::Card;
use kessel_core::CardKind;
use kessel_core::DiscardPick;
use kessel_core::Family;
use kessel_core::HandEvaluation;
use kessel_core::HandKind;
use kessel_core::PileKind;
use kessel_core::PileSource;
use kessel_core::PlayerId;
use kessel_core::PlayerView;
use kessel_core::PublicPlayer;
use kessel_core::RoundSummary;
use kessel_core::ShiftToken;
use kessel_core::TokenPlayEvent;
use kessel_core::ViewPhase;
use kessel_render::Color;
use kessel_render::Shape;

use crate::art::*;
use crate::outline;
use crate::session::BannerLine;
use crate::session::SeatDisplay;
use crate::session::TableKind;
use crate::session::TableSession;
use crate::ui;
use crate::ui::Viewport;

const BASE_W: f32 = 1000.0;
const BASE_H: f32 = 640.0;
const HOVER_SECONDS: f32 = 0.2;
const CHIP_FLIGHT_SECONDS: f32 = 0.2;
const TOKEN_REVEAL_SECONDS: f32 = 0.2;
const TOKEN_HOLD_SECONDS: f32 = 0.22;
const TOKEN_IMPACT_SECONDS: f32 = 0.38;
const REVEAL_FLIP_SECONDS: f32 = 0.45;
const DIE_POP_SECONDS: f32 = 0.2;
const BANNER_FADE_SECONDS: f32 = 0.18;
const OVERLAY_ANIM_SECONDS: f32 = 0.22;
const OVERLAY_SLIDE_DISTANCE: f32 = 26.0;
const FIRST_PILL_SIZE: [f32; 2] = [32.0, 14.0];
const FIRST_PILL_FONT: f32 = 7.4;
const FIRST_PILL_INSET: [f32; 2] = [22.0, 14.0];
const BANNER_BASE_Y: f32 = 236.0;
const PORTRAIT_HUD_HEIGHT_TOUCH: f32 = 42.0;
const PORTRAIT_HUD_HEIGHT_DESKTOP: f32 = 34.0;
const PORTRAIT_OWN_CHIP_TILE_SIZE: [f32; 2] = [52.0, 30.0];
const PORTRAIT_OWN_CHIP_GAP: f32 = 8.0;
const PORTRAIT_OPPONENT_CHIP_TILE_SIZE: [f32; 2] = [48.0, 28.0];
const PORTRAIT_OPPONENT_CHIP_GAP: f32 = 5.0;
const PORTRAIT_OPPONENT_CHIPS_Y_OFFSET: f32 = 14.0;
const PILE_FAMILIES: [Family; 4] = [Family::Sand, Family::Sand, Family::Blood, Family::Blood];
const PILE_KINDS: [PileKind; 4] = [PileKind::Discard, PileKind::Draw, PileKind::Draw, PileKind::Discard];
const HAND_CARD_BASE_SIZE: [f32; 2] = [112.0, 156.0];
const HAND_OUTSIDE_OFFSET: f32 = 124.0;
const HAND_HIT_HALF: [f32; 2] = [58.0, 80.0];
const OPPONENT_CARD_BASE_SIZE: [f32; 2] = [42.0, 58.0];
const OPPONENT_CARD_INSIDE_OFFSET: f32 = 23.0;
const OPPONENT_CARD_OUTSIDE_OFFSET: f32 = 69.0;
const OPPONENT_CARD_Y_OFFSET: f32 = 0.0;
const MY_PANEL_CENTER: [f32; 2] = [128.0, 520.0];
const MY_PANEL_HALF: [f32; 2] = [112.0, 84.0];
const OPPONENT_PANEL_HALF: [f32; 2] = [150.0, 88.0];
const OPPONENT_PANEL_Y: f32 = 122.0;

#[derive(Default)]
struct Outlines {
	seats: [outline::Outline; 4],
	piles: [outline::Outline; 4],
	discard_old: [outline::Outline; 2],
	discard_drawn: outline::Outline,
	frame: Option<Instant>,
}

impl Outlines {
	fn advance(&mut self, now: Instant, view: &PlayerView) {
		let dt = (
			self
			. frame
			. map(|previous| now.duration_since(previous).as_secs_f32().min(0.05))
			. unwrap_or(0.0)
		);
		self.frame = Some(now);
		let turn_phase = matches!(
			view.phase,
			ViewPhase::Turn | ViewPhase::Discard { .. } | ViewPhase::TokenRoll { .. }
		);
		for seat in 0..view.players.len().min(4) {
			let id = seat as PlayerId;
			let target = if id == view.you {
				view.active == Some(id) && turn_phase
			} else {
				view.active == Some(id)
			};
			self.seats[seat].animate(target, dt);
		}
		for (index, pile) in self.piles.iter_mut().enumerate() {
			pile.animate(legal_pile(view, pile_source(index)), dt);
		}
		let discard_family = match &view.phase {
			ViewPhase::Discard { family, .. }
				if view.active == Some(view.you) && view.pending_draw.is_some() =>
			{
				Some(*family)
			}
			_ => None,
		};
		for (index, outline) in self.discard_old.iter_mut().enumerate() {
			outline.animate(discard_family.map(|family| family.index()) == Some(index), dt);
		}
		self.discard_drawn.animate(discard_family.is_some(), dt);
	}

	fn seat(&self, seat: usize) -> f32 {
		self.seats[seat].strength()
	}

	fn pile(&self, index: usize) -> f32 {
		self.piles[index].strength()
	}

	fn discard_old(&self, family: Family) -> f32 {
		self.discard_old[family.index()].strength()
	}

	fn discard_drawn(&self) -> f32 {
		self.discard_drawn.strength()
	}
}

struct PendingDiscard {
	pick: DiscardPick,
	family: Family,
	old_card: Card,
	drawn_card: Card,
	sent: Instant,
}

#[derive(Clone, Copy)]
struct HeldDiscard {
	top: Option<Card>,
	count: u16,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CardSlot {
	Pile(PileSource),
	HandInside(Family),
	HandOutside(Family),
	OpponentInside { seat: PlayerId, family: Family },
	OpponentOutside { seat: PlayerId, family: Family },
}

#[derive(Clone, Copy)]
enum FlightOutline {
	None,
	DiscardDrawn,
	DiscardOld(Family),
}

impl FlightOutline {
	fn strength(self, outlines: &Outlines) -> f32 {
		match self {
			FlightOutline::None => 0.0,
			FlightOutline::DiscardDrawn => outlines.discard_drawn(),
			FlightOutline::DiscardOld(family) => outlines.discard_old(family),
		}
	}
}

struct CardFlight {
	card: Card,
	from: CardSlot,
	to: CardSlot,
	from_face_up: bool,
	to_face_up: bool,
	fade_out: bool,
	arc: f32,
	delay: f32,
	outline: FlightOutline,
	started: Instant,
}

impl CardFlight {
	fn progress(&self, now: Instant) -> f32 {
		let elapsed = now.duration_since(self.started).as_secs_f32() - self.delay;
		if elapsed <= 0.0 {
			0.0
		} else {
			(elapsed / outline::OUTLINE_SECONDS).clamp(0.0, 1.0)
		}
	}
}

struct ChipFlight {
	seat: PlayerId,
	started: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenFxAnchor {
	Player(PlayerId),
	Global,
}

struct TokenFx {
	seq: u32,
	token: ShiftToken,
	actor: PlayerId,
	destinations: Vec<TokenFxAnchor>,
	started: Instant,
	fly_started: Option<Instant>,
	impact_started: Option<Instant>,
	prime_pending: bool,
}

#[derive(Clone, Copy)]
enum ChipTile {
	Hand,
	Pot,
}

#[derive(Clone, Copy)]
enum TokenSlot {
	Empty,
	Active(ShiftToken),
	Used(ShiftToken),
	Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TokenTipTarget {
	seat: PlayerId,
	token: ShiftToken,
}

#[derive(Clone, Copy)]
struct TokenHit {
	seat: PlayerId,
	token: ShiftToken,
	center: [f32; 2],
	half: [f32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableBackContext {
	LeaveConfirm,
	TokenPanel,
	Rules,
	Default,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OverlayKind {
	LeaveConfirm,
	TokenPanel,
	Rules,
}

#[derive(Clone, Copy, Debug)]
enum OverlayMotionKind {
	Timer { from: f32, to: f32, started: Instant, duration: f32, close_on_finish: bool },
	Predictive { forward: bool },
}

#[derive(Clone, Copy, Debug)]
struct OverlayAnimation {
	kind: OverlayKind,
	visual: f32,
	motion: OverlayMotionKind,
}

struct OpponentDiscardWatch {
	seat: PlayerId,
	family: Family,
	source: PileSource,
	drawn: Option<Card>,
}

#[derive(Clone, Copy)]
struct PanelMetrics {
	center: [f32; 2],
	half: [f32; 2],
	compact: bool,
}

impl PanelMetrics {
	fn from_seat(layout: &Layout, seat: PlayerId) -> Option<PanelMetrics> {
		if seat == layout.you {
			Some(PanelMetrics {
				center: layout.my_panel_center,
				half: layout.my_panel_half,
				compact: false,
			})
		} else {
			layout
			. opponents
			. iter()
			. find(|slot| slot.player == seat)
			. map(|slot| PanelMetrics { center: slot.center, half: slot.half, compact: true })
		}
	}

	fn left(&self) -> f32 {
		self.center[0] - self.half[0]
	}

	fn right(&self) -> f32 {
		self.center[0] + self.half[0]
	}

	fn top(&self) -> f32 {
		self.center[1] - self.half[1]
	}

	fn bottom(&self) -> f32 {
		self.center[1] + self.half[1]
	}

	fn title_center(&self) -> [f32; 2] {
		[self.center[0], self.top() + 14.0]
	}

	fn chip_col_x(&self) -> f32 {
		self.left() + if self.compact { 30.0 } else { 36.0 }
	}

	fn chip_tile_size(&self) -> [f32; 2] {
		if self.compact { [44.0, 42.0] } else { [56.0, 44.0] }
	}

	fn chip_label_center(&self, tile: ChipTile) -> [f32; 2] {
		let y = match (self.compact, tile) {
			(false, ChipTile::Hand) => self.top() + 32.0,
			(false, ChipTile::Pot) => self.top() + 93.0,
			(true, ChipTile::Hand) => self.top() + 29.0,
			(true, ChipTile::Pot) => self.top() + 84.0,
		};
		[self.chip_col_x(), y]
	}

	fn chip_tile_center(&self, tile: ChipTile) -> [f32; 2] {
		let y = match (self.compact, tile) {
			(false, ChipTile::Hand) => self.top() + 61.0,
			(false, ChipTile::Pot) => self.top() + 122.0,
			(true, ChipTile::Hand) => self.top() + 55.0,
			(true, ChipTile::Pot) => self.top() + 110.0,
		};
		[self.chip_col_x(), y]
	}

	fn token_col_x(&self) -> f32 {
		self.right() - if self.compact { 30.0 } else { 74.0 }
	}

	fn token_slot_size(&self) -> [f32; 2] {
		if self.compact { [46.0, 34.0] } else { [132.0, 32.0] }
	}

	fn token_slot_center(&self, index: usize) -> [f32; 2] {
		let start = self.top() + if self.compact { 48.0 } else { 46.0 };
		[self.token_col_x(), start + index as f32 * 40.0]
	}

	fn footer_center(&self) -> [f32; 2] {
		[
			self.center[0],
			self.bottom() - if self.compact { 12.0 } else { 14.0 },
		]
	}
}

#[derive(Default)]
pub struct SceneOut {
	pub background: Vec<Shape>,
	pub shapes: Vec<Shape>,
	pub texts: Vec<SceneText>,
}

pub struct TableScreen {
	pub session: TableSession,
	pub leave_requested: bool,
	leave_confirm: bool,
	token_panel: bool,
	pinned_token_tip: Option<TokenTipTarget>,
	show_rules: bool,
	overlay_animation: Option<OverlayAnimation>,
	pick_selection: Vec<ShiftToken>,
	last_token_clicked: Option<ShiftToken>,
	pile_hover: [f32; 4],
	card_hover: [f32; 3],
	outlines: Outlines,
	hover_frame: Option<Instant>,
	card_hover_frame: Option<Instant>,
	discard_arrival: Option<Instant>,
	pending_discard: Option<PendingDiscard>,
	card_flights: Vec<CardFlight>,
	chip_flights: Vec<ChipFlight>,
	last_chip_state: Option<[(u8, u8); 4]>,
	last_seen_piles: [HeldDiscard; 2],
	discard_hold: [Option<HeldDiscard>; 2],
	opponent_discard_watch: Option<OpponentDiscardWatch>,
	seen_token_seq: u32,
	token_fx: Option<TokenFx>,
	token_impacts: [Option<Instant>; 4],
	global_impact: Option<Instant>,
	seen_banner_seq: u64,
	banner_anim: Option<Instant>,
}

impl TableScreen {
	pub fn new(session: TableSession) -> TableScreen {
		let last_seen_piles = snapshot_discards(&session.view);
		TableScreen {
			session,
			leave_requested: false,
			leave_confirm: false,
			token_panel: false,
			pinned_token_tip: None,
			show_rules: false,
			overlay_animation: None,
			pick_selection: Vec::new(),
			last_token_clicked: None,
			pile_hover: [0.0; 4],
			card_hover: [0.0; 3],
			outlines: Outlines::default(),
			hover_frame: None,
			card_hover_frame: None,
			discard_arrival: None,
			pending_discard: None,
			card_flights: Vec::new(),
			chip_flights: Vec::new(),
			last_chip_state: None,
			last_seen_piles,
			discard_hold: [None, None],
			opponent_discard_watch: None,
			seen_token_seq: 0,
			token_fx: None,
			token_impacts: [None; 4],
			global_impact: None,
			seen_banner_seq: 0,
			banner_anim: None,
		}
	}

	pub fn poll(&mut self) {
		self.session.poll();
	}

	pub fn shutdown(&self) {
		match &self.session.kind {
			TableKind::Solo => {}
			TableKind::Host(handle) => handle.shutdown(),
			TableKind::Client(handle) => handle.shutdown(),
		}
	}

	fn update_discard_holds(&mut self) {
		for family in [Family::Sand, Family::Blood] {
			let index = family.index();
			let incoming = pile_accepting_flight(
				&self.card_flights,
				PileSource { family, kind: PileKind::Discard },
			);
			if incoming {
				if self.discard_hold[index].is_none() {
					self.discard_hold[index] = Some(self.last_seen_piles[index]);
				}
			} else {
				self.discard_hold[index] = None;
			}
		}
	}

	pub fn handle_back(&mut self) {
		if self.leave_confirm {
			self.close_overlay(OverlayKind::LeaveConfirm);
		} else if self.token_panel {
			self.close_overlay(OverlayKind::TokenPanel);
		} else if self.show_rules {
			self.close_overlay(OverlayKind::Rules);
		} else {
			self.request_leave();
		}
	}

	pub fn back_context(&self) -> TableBackContext {
		if self.leave_confirm {
			TableBackContext::LeaveConfirm
		} else if self.token_panel {
			TableBackContext::TokenPanel
		} else if self.show_rules {
			TableBackContext::Rules
		} else {
			TableBackContext::Default
		}
	}

	pub fn predictive_back_started(&mut self, context: TableBackContext, progress: f32) {
		let eased = outline::smoothstep(progress.clamp(0.0, 1.0));
		match context {
			TableBackContext::Default => {
				self.leave_confirm = true;
				self.token_panel = false;
				self.show_rules = false;
				self.overlay_animation = Some(OverlayAnimation {
					kind: OverlayKind::LeaveConfirm,
					visual: eased,
					motion: OverlayMotionKind::Predictive { forward: true },
				});
			}
			TableBackContext::LeaveConfirm
			| TableBackContext::TokenPanel
			| TableBackContext::Rules => {
				let kind = match context {
					TableBackContext::LeaveConfirm => OverlayKind::LeaveConfirm,
					TableBackContext::TokenPanel => OverlayKind::TokenPanel,
					_ => OverlayKind::Rules,
				};
				if !self.overlay_open(kind) {
					return;
				}
				self.overlay_animation = Some(OverlayAnimation {
					kind,
					visual: 1.0 - eased,
					motion: OverlayMotionKind::Predictive { forward: false },
				});
			}
		}
	}

	pub fn predictive_back_progress(&mut self, progress: f32) {
		let eased = outline::smoothstep(progress.clamp(0.0, 1.0));
		if let Some(animation) = self.overlay_animation.as_mut() {
			if let OverlayMotionKind::Predictive { forward } = animation.motion {
				animation.visual = if forward { eased } else { 1.0 - eased };
			}
		}
	}

	pub fn predictive_back_cancelled(&mut self) {
		let Some(animation) = self.overlay_animation else {
			return;
		};
		let OverlayMotionKind::Predictive { forward } = animation.motion else {
			return;
		};
		let visual = animation.visual.clamp(0.0, 1.0);
		let (to, close_on_finish, remaining) = if forward {
			(0.0, true, visual)
		} else {
			(1.0, false, 1.0 - visual)
		};
		let duration = (OVERLAY_ANIM_SECONDS * remaining.max(0.25)).max(0.06);
		self.overlay_animation = Some(OverlayAnimation {
			kind: animation.kind,
			visual,
			motion: OverlayMotionKind::Timer {
				from: visual,
				to,
				started: Instant::now(),
				duration,
				close_on_finish,
			},
		});
	}

	pub fn predictive_back_invoked(&mut self) {
		let Some(animation) = self.overlay_animation else {
			return;
		};
		let OverlayMotionKind::Predictive { forward } = animation.motion else {
			return;
		};
		let visual = animation.visual.clamp(0.0, 1.0);
		let (to, close_on_finish, remaining) = if forward {
			(1.0, false, 1.0 - visual)
		} else {
			(0.0, true, visual)
		};
		if remaining <= 0.001 {
			if close_on_finish {
				self.finish_overlay_close(animation.kind);
			} else {
				self.overlay_animation = None;
			}
			return;
		}
		let duration = (OVERLAY_ANIM_SECONDS * remaining.max(0.25)).max(0.06);
		self.overlay_animation = Some(OverlayAnimation {
			kind: animation.kind,
			visual,
			motion: OverlayMotionKind::Timer {
				from: visual,
				to,
				started: Instant::now(),
				duration,
				close_on_finish,
			},
		});
	}

	fn overlay_open(&self, kind: OverlayKind) -> bool {
		match kind {
			OverlayKind::LeaveConfirm => self.leave_confirm,
			OverlayKind::TokenPanel => self.token_panel,
			OverlayKind::Rules => self.show_rules,
		}
	}

	fn finish_overlay_close(&mut self, kind: OverlayKind) {
		match kind {
			OverlayKind::LeaveConfirm => self.leave_confirm = false,
			OverlayKind::TokenPanel => self.token_panel = false,
			OverlayKind::Rules => self.show_rules = false,
		}
		if self.overlay_animation.map(|animation| animation.kind) == Some(kind) {
			self.overlay_animation = None;
		}
	}

	fn open_overlay(&mut self, kind: OverlayKind) {
		self.leave_confirm = kind == OverlayKind::LeaveConfirm;
		self.token_panel = kind == OverlayKind::TokenPanel;
		self.show_rules = kind == OverlayKind::Rules;
		self.overlay_animation = Some(OverlayAnimation {
			kind,
			visual: 0.0,
			motion: OverlayMotionKind::Timer {
				from: 0.0,
				to: 1.0,
				started: Instant::now(),
				duration: OVERLAY_ANIM_SECONDS,
				close_on_finish: false,
			},
		});
	}

	fn close_overlay(&mut self, kind: OverlayKind) {
		if !self.overlay_open(kind) {
			return;
		}
		let visual = self.overlay_visual(kind);
		let duration = (OVERLAY_ANIM_SECONDS * visual.max(0.25)).max(0.06);
		self.overlay_animation = Some(OverlayAnimation {
			kind,
			visual,
			motion: OverlayMotionKind::Timer {
				from: visual,
				to: 0.0,
				started: Instant::now(),
				duration,
				close_on_finish: true,
			},
		});
	}

	fn overlay_visual(&self, kind: OverlayKind) -> f32 {
		match self.overlay_animation {
			Some(animation) if animation.kind == kind => animation.visual.clamp(0.0, 1.0),
			_ => 1.0,
		}
	}

	fn overlay_motion(&self, kind: OverlayKind) -> ui::WindowMotion {
		let visual = self.overlay_visual(kind);
		let interactive = (
			self
			. overlay_animation
			. map(|animation| animation.kind != kind)
			. unwrap_or(true)
		);
		ui::WindowMotion {
			alpha: visual,
			offset_y: (1.0 - visual) * OVERLAY_SLIDE_DISTANCE,
			interactive,
		}
	}

	fn advance_overlay_animation(&mut self, now: Instant) {
		let Some(animation) = self.overlay_animation.as_mut() else {
			return;
		};
		let OverlayMotionKind::Timer {
			from,
			to,
			started,
			duration,
			close_on_finish,
		} = animation.motion else {
			return;
		};
		let progress = now.duration_since(started).as_secs_f32() / duration.max(0.001);
		if progress < 1.0 {
			animation.visual = from + (to - from) * outline::smoothstep(progress);
			return;
		}
		let kind = animation.kind;
		self.overlay_animation = None;
		if close_on_finish {
			self.finish_overlay_close(kind);
		}
	}

	fn request_leave(&mut self) {
		self.open_overlay(OverlayKind::LeaveConfirm);
	}

	pub fn render(
		&mut self,
		ctx: &Context,
		out: &mut SceneOut,
		viewport: Viewport,
		card_style: &mut CardStyle,
	) {
		let now = Instant::now();
		self.advance_overlay_animation(now);
		let style = *card_style;
		let banner_seq = self.session.banner.as_ref().map(|banner| banner.seq);
		if let Some(seq) = banner_seq {
			if seq != self.seen_banner_seq {
				self.seen_banner_seq = seq;
				self.banner_anim = Some(now);
			}
		}
		let view = self.session.view.clone();
		let seats = self.session.seats.clone();
		let paid = self.advance_chip_flights(now, &view);
		self.advance_opponent_discards(now, &view, &paid);
		self.advance_token_fx(now, &view);
		let [page, page_h] = viewport.content_size();
		let portrait_ok = page_h > page * 1.08;
		if page < 320.0 || page_h < 360.0 || (!portrait_ok && page < 520.0) {
			self.rotate_prompt(ctx, viewport, &view);
			self.session.report_animations(None);
			return;
		}
		let layout = Layout::new(&view, viewport);

		// 1. What kind of interaction is open right now?
		let connected = self.session.is_connected();
		let phase = &view.phase;
		let discard_active = (
			matches!(phase, ViewPhase::Discard { .. })
			&& view.active == Some(view.you)
			&& view.pending_draw.is_some()
		);
		let pick_modal = matches!(phase, ViewPhase::TokenPick) && !view.your_picked;
		let roll_modal = matches!(phase, ViewPhase::TokenRoll { .. }) && view.active == Some(view.you);
		let reveal_modal = (
			matches!(phase, ViewPhase::Reveal)
			&& view.dice_offer.map(|offer| offer.player) == Some(view.you)
		);
		let summary_modal = matches!(phase, ViewPhase::RoundEnd | ViewPhase::GameOver);
		let modal_open = pick_modal || roll_modal || reveal_modal || summary_modal;
		let overlays_open = modal_open || self.token_panel || self.show_rules || self.leave_confirm;

		if discard_active {
			if self.discard_arrival.is_none() {
				self.discard_arrival = Some(now);
				self.token_panel = false;
				if let ViewPhase::Discard { family, source } = &view.phase {
					if let Some(drawn) = view.pending_draw {
						self.card_flights.push(CardFlight {
							card: drawn,
							from: CardSlot::Pile(*source),
							to: CardSlot::HandOutside(*family),
							from_face_up: true,
							to_face_up: true,
							fade_out: false,
							arc: 22.0,
							delay: if paid[usize::from(view.you)] {
								CHIP_FLIGHT_SECONDS
							} else {
								0.0
							},
							outline: FlightOutline::DiscardDrawn,
							started: now,
						});
					}
				}
			}
			let pending_expired = (
				self
				. pending_discard
				. as_ref()
				. map(|pending| now.duration_since(pending.sent).as_secs_f32() > 2.0)
				. unwrap_or(false)
			);
			if pending_expired {
				self.pending_discard = None;
			}
		} else {
			self.discard_arrival = None;
			if let Some(pending) = self.pending_discard.take() {
				let discard_source = PileSource { family: pending.family, kind: PileKind::Discard };
				match pending.pick {
					DiscardPick::Drawn => {
						self.card_flights.push(CardFlight {
							card: pending.drawn_card,
							from: CardSlot::HandOutside(pending.family),
							to: CardSlot::Pile(discard_source),
							from_face_up: true,
							to_face_up: true,
							fade_out: true,
							arc: 18.0,
							delay: 0.0,
							outline: FlightOutline::DiscardDrawn,
							started: now,
						});
					}
					DiscardPick::FromHand => {
						self.card_flights.push(CardFlight {
							card: pending.old_card,
							from: CardSlot::HandInside(pending.family),
							to: CardSlot::Pile(discard_source),
							from_face_up: true,
							to_face_up: true,
							fade_out: true,
							arc: 18.0,
							delay: 0.0,
							outline: FlightOutline::DiscardOld(pending.family),
							started: now,
						});
						self.card_flights.push(CardFlight {
							card: pending.drawn_card,
							from: CardSlot::HandOutside(pending.family),
							to: CardSlot::HandInside(pending.family),
							from_face_up: true,
							to_face_up: true,
							fade_out: false,
							arc: 4.0,
							delay: 0.0,
							outline: FlightOutline::DiscardOld(pending.family),
							started: now,
						});
					}
				}
			}
		}
		self
		. card_flights
		. retain(|flight| flight.progress(now) < 1.0);
		let arrival_done = match &view.phase {
			ViewPhase::Discard { family, .. } => {
				let arriving = (
					self
					. card_flights
					. iter()
					. any(|flight| flight.to == CardSlot::HandOutside(*family))
				);
				!arriving
			}
			_ => true,
		};
		let discard_ready = discard_active && arrival_done && self.pending_discard.is_none();
		let hover_allowed = connected && !overlays_open && !ctx.egui_wants_pointer_input();
		let pointer = ctx.input(|input| input.pointer.hover_pos());
		let hovered = if hover_allowed {
			pointer.and_then(|pos| hovered_pile(&layout, &view, [pos.x, pos.y]))
		} else {
			None
		};
		let hovered_card = if hover_allowed && discard_ready {
			pointer.and_then(|pos| discard_hover_slot(&layout, &view, [pos.x, pos.y]))
		} else {
			None
		};
		self.advance_pile_hover(now, hovered);
		self.advance_card_hover(now, hovered_card);
		self.outlines.advance(now, &view);
		if hovered.is_some() || hovered_card.is_some() {
			ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
		}

		// 2. Scene shapes and the text that floats above them.
		self.update_discard_holds();
		self.build_scene(out, &layout, &view, &seats, now, style);
		self.last_seen_piles = snapshot_discards(&view);
		let painter = ctx.layer_painter(egui::LayerId::new(
			egui::Order::Background,
			egui::Id::unique("table_scene_texts"),
		));
		paint_texts(&painter, &out.texts);

		// 3. Pile and discard clicks (only when nothing else is in the way and we are online).
		if connected && !overlays_open {
			self.handle_pile_click(ctx, &layout, &view);
		}
		if connected && !overlays_open && discard_ready {
			self.handle_discard_click(ctx, &layout, &view, now);
		}

		// 4. HUD and overlays.
		self.top_bar(ctx, &layout, &view, card_style);
		self.effects_strip(ctx, &layout, &view);
		self.action_banner(ctx, &layout, &view, &seats, now);
		self.action_area(ctx, &layout, &view, &seats);
		self.status_banner(ctx, &layout);
		self.host_takeover_buttons(ctx, &layout, &seats);
		if !modal_open && !self.leave_confirm {
			let token_motion = self.overlay_motion(OverlayKind::TokenPanel);
			let rules_motion = self.overlay_motion(OverlayKind::Rules);
			self.token_panel_window(ctx, &layout, &view, &seats, viewport, token_motion);
			self.rules_window(ctx, &layout, viewport, rules_motion);
		}
		if pick_modal {
			self.token_pick_window(ctx, &view, viewport);
		}
		if roll_modal {
			self.prime_window(ctx, &view, viewport);
		}
		if reveal_modal {
			self.reveal_window(ctx, &view, &seats, viewport);
		}
		if summary_modal {
			self.summary_window(ctx, &view, &seats, viewport);
		}
		if self.leave_confirm {
			let motion = self.overlay_motion(OverlayKind::LeaveConfirm);
			self.leave_confirm_window(ctx, viewport, motion);
		}
		let overlays_blocking = (
			modal_open || self.token_panel || self.show_rules || self.leave_confirm
		);
		if overlays_blocking {
			self.pinned_token_tip = None;
		} else {
			self.handle_token_tap(ctx, &layout, &view);
			self.token_tooltip_callout(ctx, &layout, &view);
		}
		if connected && !overlays_open {
			self.pile_hover_callout(ctx, &layout, &view);
			if discard_active {
				self.discard_hover_callout(ctx, &layout, &view);
			}
		}
		let deadline = self.animation_deadline(&view, now);
		self.session.report_animations(deadline);
	}

	fn animation_deadline(&self, view: &PlayerView, now: Instant) -> Option<Instant> {
		let mut deadline: Option<Instant> = None;
		let include = |deadline: Option<Instant>, end: Instant| -> Option<Instant> {
			if end > now {
				Some(deadline.map_or(end, |current| current.max(end)))
			} else {
				deadline
			}
		};
		for flight in &self.card_flights {
			let duration = flight.delay + outline::OUTLINE_SECONDS;
			deadline = include(deadline, flight.started + Duration::from_secs_f32(duration));
		}
		for flight in &self.chip_flights {
			let end = flight.started + Duration::from_secs_f32(CHIP_FLIGHT_SECONDS);
			deadline = include(deadline, end);
		}
		if let Some(fx) = &self.token_fx {
			deadline = include(deadline, token_fx_deadline(fx));
		}
		if let Some(started) = self.session.reveal_started {
			let end = started + Duration::from_secs_f32(REVEAL_FLIP_SECONDS);
			deadline = include(deadline, end);
		}
		if matches!(view.phase, ViewPhase::Reveal | ViewPhase::TokenRoll { .. }) {
			let end = self.session.last_change + Duration::from_secs_f32(DIE_POP_SECONDS);
			deadline = include(deadline, end);
		}
		deadline
	}

	fn rotate_prompt(&mut self, ctx: &Context, viewport: Viewport, view: &PlayerView) {
		let width = viewport.fit_width(300.0, 16.0);
		let [offset_x, offset_y] = viewport.content_center_offset();
		// Keep the wgpu clear colour alive behind the message.
		egui::Area::new(egui::Id::unique("rotate_prompt"))
		. order(egui::Order::Foreground)
		. anchor(Align2::CENTER_CENTER, [offset_x, offset_y])
		. constrain_to(viewport.content_rect())
		. show(ctx, |ui| {
			ui.set_width(width);
			ui.vertical_centered(|ui| {
				ui.label(RichText::new("Rotate your device").size(22.0).strong().color(c32(GOLD)));
				ui.add_space(8.0);
				ui
				. add(
					egui::Label::new(
						RichText::new(
							"Kessel Sabacc is played in landscape. Widen the window to sit at the table.",
						)
						. size(14.0),
					)
					. wrap(),
				);
				ui.add_space(12.0);
				if ui.add(ui::button("Leave table", 16.0, viewport)).clicked() {
					self.leave_requested = true;
				}
			});
		});
		let _ = view;
	}

	// ---- scene -------------------------------------------------------------------

	fn build_scene(
		&self,
		out: &mut SceneOut,
		layout: &Layout,
		view: &PlayerView,
		seats: &[SeatDisplay],
		now: Instant,
		style: CardStyle,
	) {
		let shapes = &mut out.shapes;
		let texts = &mut out.texts;
		let s = layout.s;
		let ui_scale = (s * 1.4).clamp(0.7, 1.6);
		let w = layout.w;
		let h = layout.h;
		let pulse = (
			((now.duration_since(self.session.last_change).as_secs_f32() * 3.2).sin() * 0.5 + 0.5)
			. clamp(0.0, 1.0)
		);
		let since_change = now.duration_since(self.session.last_change).as_secs_f32();
		let pop = 1.0 + 0.06 * (1.0 - (since_change / DIE_POP_SECONDS).clamp(0.0, 1.0)).powi(2);

		// Table felt and ring are static for a given screen size; the renderer caches them.
		out
		. background
		. push(Shape::ellipse([w * 0.5, h * 0.52], [w * 0.62, h * 0.70], FELT));
		out
		. background
		. push(Shape::ellipse([w * 0.5, h * 0.52], [w * 0.54, h * 0.60], FELT_LIGHT.with_alpha(0.55)));
		out
		. background
		. push(Shape::ellipse([w * 0.5, h * 0.52], [w * 0.50, h * 0.55], FELT.with_alpha(0.75)));
		let ring_center = layout.map(layout.ring_center);
		out
		. background
		. push(Shape::ellipse(ring_center, [layout.sc(150.0), layout.sc(74.0)], GOLD.with_alpha(0.07)));
		out
		. background
		. push(Shape::ellipse(ring_center, [layout.sc(144.0), layout.sc(68.0)], FELT.with_alpha(0.9)));
		let _ = s;

		// Reveal flip animation progress.
		let flip = (
			self
			. session
			. reveal_started
			. map(|started| (
				(now.duration_since(started).as_secs_f32()) / REVEAL_FLIP_SECONDS
			).clamp(0.0, 1.0))
			. unwrap_or(1.0)
		);
		let flip_squash = -(flip * PI).cos();
		let revealed_phase = matches!(
			view.phase,
			ViewPhase::Reveal | ViewPhase::RoundEnd | ViewPhase::GameOver,
		);

		// Opponent panels.
		for slot in &layout.opponents {
			let player = &view.players[usize::from(slot.player)];
			let display = seats.get(usize::from(slot.player));
			let name = display.map(|info| info.name.clone()).unwrap_or_else(|| format!(
				"Seat {}",
				slot.player + 1,
			));
			let seat_index = usize::from(slot.player);
			let is_first = view.starting_player == slot.player;
			let is_active = view.active == Some(slot.player);
			let active = self.outlines.seat(seat_index);
			let metrics = PanelMetrics::from_seat(layout, slot.player).expect("opponent panel");
			let impact = self.token_impact_strength(seat_index, now);
			draw_panel_shell(
				shapes,
				layout,
				metrics,
				active,
				active.max(impact),
				pulse,
				player.eliminated,
			);
			let name_color = if player.eliminated { TEXT_DIM } else { CREAM };
			texts.push(SceneText::new(
				layout.map(metrics.title_center()),
				name.clone(),
				layout.font(if layout.portrait { 12.0 } else { 13.5 }),
				name_color,
				Align2::CENTER_CENTER,
			));
			let token_slots = opponent_token_slots(player);
			let chip_animating = self.chip_flights.iter().any(|flight| flight.seat == slot.player);
			let (shown_chips, shown_pot) = animated_chip_counts(
				player.chips,
				player.hand_pot,
				chip_animating,
			);
			if layout.portrait {
				if let Some((hand_center, pot_center, _)) = layout.portrait_chip_tiles(slot.player) {
					draw_compact_chip_tiles(
						shapes,
						texts,
						layout,
						(hand_center, pot_center),
						PORTRAIT_OPPONENT_CHIP_TILE_SIZE,
						shown_chips,
						shown_pot,
						8.5,
					);
				}
				draw_compact_token_row(
					shapes,
					texts,
					layout,
					[slot.center[0], slot.center[1] + 46.0],
					token_slots,
					26.0,
					10.5,
					7.2,
				);
			} else {
				draw_chip_column(shapes, texts, layout, metrics, shown_chips, shown_pot);
				draw_token_column(shapes, texts, layout, metrics, token_slots);
			}

			// Cards: small, face down until the reveal.
			let card_size = opponent_card_size(layout);
			let card_face = player.hand;
			for index in 0..2usize {
				let family = match index {
					0 => Family::Sand,
					_ => Family::Blood,
				};
				let settling = (
					self
					. card_flights
					. iter()
					. any(|flight| {
						flight.to == CardSlot::OpponentInside { seat: slot.player, family }
					})
				);
				if settling {
					continue;
				}
				let [cx, cy] = opponent_card_center(layout, slot.center, family, false);
				let face_up = (
					revealed_phase
					&& card_face.is_some()
					&& !player.eliminated
					|| (revealed_phase && card_face.is_some() && player.eliminated)
				);
				let back = Card::new(family, CardKind::Number(1));
				let face = card_face.map(|hand| hand[index]).or(Some(back));
				let squash = if revealed_phase && card_face.is_some() { flip_squash } else { 1.0 };
				draw_card(
					shapes,
					texts,
					[cx, cy],
					card_size,
					face,
					face_up,
					1.0,
					squash,
					ui_scale,
					style,
				);
			}
			let draw_pending = (
				self
				. card_flights
				. iter()
				. any(|flight| {
					matches!(flight.to, CardSlot::OpponentOutside { seat, .. } if seat == slot.player)
				})
			);
			if let Some(watch) = &self.opponent_discard_watch {
				if watch.seat == slot.player && !draw_pending {
					let [cx, cy] = opponent_card_center(layout, slot.center, watch.family, true);
					let (face, face_up) = match (watch.source.kind, watch.drawn) {
						(PileKind::Discard, Some(card)) => (Some(card), true),
						_ => (Some(Card::new(watch.family, CardKind::Number(1))), false),
					};
					draw_card(
						shapes,
						texts,
						[cx, cy],
						card_size,
						face,
						face_up,
						1.0,
						1.0,
						ui_scale,
						style,
					);
				}
			}

			// Tags: turn, stand, immune, embargo, offline, out.
			let mut tags: Vec<String> = Vec::new();
			if player.eliminated {
				tags.push("OUT".to_string());
			} else {
				if (
					is_active
					&& matches!(
						view.phase,
						ViewPhase::Turn | ViewPhase::Discard { .. } | ViewPhase::TokenRoll { .. }
					)
				) {
					tags.push("TURN".to_string());
				}
				if player.in_stand {
					tags.push("STAND".to_string());
				}
				if view.effects.immune.get(seat_index).copied().unwrap_or(false) {
					tags.push("IMMUNE".to_string());
				}
				if view.effects.embargoed.get(seat_index).copied().unwrap_or(false) {
					tags.push("EMBARGO".to_string());
				}
				if (
					!display.map(|info| info.connected).unwrap_or(true)
					&& !display.map(|info| info.is_bot).unwrap_or(false)
				) {
					tags.push("OFFLINE".to_string());
				}
			}
			let tag_text = if tags.is_empty() { format!(
				"{} tokens left",
				player.tokens_left,
			) } else { tags.join(" - ") };
			let tag_color = if player.eliminated {
				DANGER
			} else {
				TEXT_DIM.mix(GOLD, active)
			};
			texts.push(SceneText::new(
				layout.map(metrics.footer_center()),
				tag_text,
				layout.font(9.5),
				tag_color,
				Align2::CENTER_CENTER,
			));
			if is_first {
				draw_first_pill(
					shapes,
					texts,
					layout,
					[
						metrics.left() + FIRST_PILL_INSET[0],
						metrics.top() + FIRST_PILL_INSET[1],
					],
				);
			}
		}

		// Center piles.
		let names = layout.pile_names();
		let pile_name_font = layout.font(if layout.portrait { 9.0 } else { 10.5 });
		let pile_count_font = layout.font(if layout.portrait { 10.0 } else { 11.5 });
		for (index, slot) in layout.piles.iter().enumerate() {
			let family = PILE_FAMILIES[index];
			let kind = PILE_KINDS[index];
			let base_center = layout.map(slot.center);
			let base_size = [layout.sc(slot.half[0] * 2.0), layout.sc(slot.half[1] * 2.0)];
			let hover = outline::smoothstep(self.pile_hover[index]);
			let center = [base_center[0], base_center[1] - layout.sc(8.0) * hover];
			let grow = 1.0 + 0.05 * hover;
			let size = [base_size[0] * grow, base_size[1] * grow];
			let legal = self.outlines.pile(index);
			let count_color = CREAM.mix(GOLD, legal);
			let shadow_alpha = (1.0 - legal).clamp(0.0, 1.0);
			let pile = view.piles.family(family);
			let (display_top, display_count) = match self.discard_hold[family.index()] {
				Some(held) => (held.top, held.count),
				None => (pile.discard_top, pile.discard_count),
			};
			match kind {
				PileKind::Draw => {
					if pile.draw_count > 0 {
						// A second offset card underneath hints at a stack.
						if shadow_alpha > 0.001 {
							let geometry = card_geometry(size);
							push_card_silhouette(
								shapes,
								[center[0] + layout.sc(4.0), center[1] + layout.sc(4.0)],
								geometry,
								0.0,
								Color::rgba(0.0, 0.0, 0.0, 0.4 * shadow_alpha),
							);
						}
						draw_card_shadow(shapes, center, size, shadow_alpha);
						outline::draw_card(shapes, center, size, legal, pulse, layout.s);
						let hidden = Card::new(family, CardKind::Number(1));
						draw_card_body(
							shapes,
							texts,
							center,
							size,
							Some(hidden),
							false,
							1.0,
							1.0,
							ui_scale,
							style,
						);
					} else {
						outline::draw_card(shapes, center, size, legal, pulse, layout.s);
						draw_placeholder_card_back(shapes, center, size, family, 1.0);
					}
					texts.push(SceneText::new([
						base_center[0],
						base_center[1] + base_size[1] * 0.5 + layout.sc(15.0),
					], names[index], pile_name_font, TEXT_DIM, Align2::CENTER_CENTER));
					texts.push(SceneText::new(
						[base_center[0], base_center[1] + base_size[1] * 0.5 + layout.sc(29.0)],
						format!("{} cards", pile.draw_count),
						pile_count_font,
						count_color,
						Align2::CENTER_CENTER,
					));
				}
				PileKind::Discard => {
					if let Some(top) = display_top {
						if shadow_alpha > 0.001 {
							let geometry = card_geometry(size);
							push_card_silhouette(
								shapes,
								[center[0] + layout.sc(4.0), center[1] + layout.sc(4.0)],
								geometry,
								0.0,
								Color::rgba(0.0, 0.0, 0.0, 0.4 * shadow_alpha),
							);
						}
						draw_card_shadow(shapes, center, size, shadow_alpha);
						outline::draw_card(shapes, center, size, legal, pulse, layout.s);
						draw_card_body(
							shapes,
							texts,
							center,
							size,
							Some(top),
							true,
							1.0,
							1.0,
							ui_scale,
							style,
						);
					} else {
						outline::draw_card(shapes, center, size, legal, pulse, layout.s);
						draw_placeholder_card_back(shapes, center, size, family, 1.0);
					}
					texts.push(SceneText::new([
						base_center[0],
						base_center[1] + base_size[1] * 0.5 + layout.sc(15.0),
					], names[index], pile_name_font, TEXT_DIM, Align2::CENTER_CENTER));
					texts.push(SceneText::new(
						[base_center[0], base_center[1] + base_size[1] * 0.5 + layout.sc(29.0)],
						format!("{} card(s)", display_count),
						pile_count_font,
						count_color,
						Align2::CENTER_CENTER,
					));
				}
			}
		}

		if !layout.portrait {
			// My seat panel.
			let my_seat = usize::from(view.you);
			let me = &view.players[my_seat];
			let my_active = self.outlines.seat(my_seat);
			let my_metrics = PanelMetrics::from_seat(layout, view.you).expect("my panel");
			let my_impact = self.token_impact_strength(my_seat, now);
			draw_panel_shell(
				shapes,
				layout,
				my_metrics,
				my_active,
				my_active.max(my_impact),
				pulse,
				false,
			);
			texts.push(SceneText::new(
				layout.map(my_metrics.title_center()),
				"You",
				layout.font(15.0),
				CREAM,
				Align2::CENTER_CENTER,
			));
			let chip_animating = self.chip_flights.iter().any(|flight| flight.seat == view.you);
			let (shown_chips, shown_pot) = animated_chip_counts(
				me.chips,
				me.hand_pot,
				chip_animating,
			);
			draw_chip_column(shapes, texts, layout, my_metrics, shown_chips, shown_pot);
			let my_token_slots = own_token_slots(view);
			draw_token_column(shapes, texts, layout, my_metrics, my_token_slots);
			let mut my_tags: Vec<String> = Vec::new();
			if me.in_stand {
				my_tags.push("STAND".to_string());
			}
			if view.effects.immune.get(my_seat).copied().unwrap_or(false) {
				my_tags.push("IMMUNE".to_string());
			}
			if view.effects.embargoed.get(my_seat).copied().unwrap_or(false) {
				my_tags.push("EMBARGOED".to_string());
			}
			if view.turn_free_draw {
				my_tags.push("FREE DRAW".to_string());
			}
			if !my_tags.is_empty() {
				texts.push(SceneText::new(
					layout.map(my_metrics.footer_center()),
					my_tags.join(" - "),
					layout.font(10.5),
					GOLD,
					Align2::CENTER_CENTER,
				));
			}
			if view.starting_player == view.you {
				draw_first_pill(
					shapes,
					texts,
					layout,
					[
						my_metrics.left() + FIRST_PILL_INSET[0],
						my_metrics.top() + FIRST_PILL_INSET[1],
					],
				);
			}
		}

		// My hand: face up, larger. Drawn cards sit outside their family until discarded.
		if let Some(hand) = view.your_hand {
			let hand_size = layout.hand_card_size();
			let discard_draw = match &view.phase {
				ViewPhase::Discard { family, source }
					if view.active == Some(view.you) && view.pending_draw.is_some() =>
				{
					view.pending_draw.map(|card| (*family, *source, card))
				}
				_ => None,
			};
			for index in 0..2usize {
				let family = match index {
					0 => Family::Sand,
					_ => Family::Blood,
				};
				let settling = (
					self
					. card_flights
					. iter()
					. any(|flight| flight.to == CardSlot::HandInside(family))
				);
				if settling {
					continue;
				}
				let mut center = layout.hand_center(family);
				let choose = discard_draw.map(|(family, _, _)| family) == Some(family);
				let hover = if choose { outline::smoothstep(self.card_hover[index]) } else { 0.0 };
				center[1] -= layout.sc(8.0) * hover;
				let grow = (
					(if index == 0 { pop } else { 1.0 }) * (1.0 + 0.05 * hover)
				);
				let card_size = [hand_size[0] * grow, hand_size[1] * grow];
				let outline_strength = self.outlines.discard_old(family);
				draw_card_shadow(
					shapes,
					center,
					card_size,
					(1.0 - outline_strength).clamp(0.0, 1.0),
				);
				outline::draw_card(
					shapes,
					center,
					card_size,
					outline_strength,
					pulse,
					layout.s,
				);
				draw_card_body(
					shapes,
					texts,
					center,
					card_size,
					Some(hand[index]),
					true,
					1.0,
					1.0,
					ui_scale,
					style,
				);
			}
			if let Some((family, _source, drawn)) = discard_draw {
				let arriving = (
					self
					. card_flights
					. iter()
					. any(|flight| flight.to == CardSlot::HandOutside(family))
				);
				if !arriving {
					let hover = outline::smoothstep(self.card_hover[2]);
					let base_center = layout.outside_hand_center(family);
					let center = [base_center[0], base_center[1] - layout.sc(8.0) * hover];
					let grow = 1.0 + 0.05 * hover;
					let card_size = [hand_size[0] * grow, hand_size[1] * grow];
					let outline_strength = self.outlines.discard_drawn();
					draw_card_shadow(
						shapes,
						center,
						card_size,
						(1.0 - outline_strength).clamp(0.0, 1.0),
					);
					outline::draw_card(
						shapes,
						center,
						card_size,
						outline_strength,
						pulse,
						layout.s,
					);
					draw_card_body(
						shapes,
						texts,
						center,
						card_size,
						Some(drawn),
						true,
						1.0,
						1.0,
						ui_scale,
						style,
					);
				}
			}
		} else if matches!(view.phase, ViewPhase::TokenPick) {
			let center = layout.map(layout.pick_prompt_center);
			texts.push(SceneText::new(
				center,
				"Pick your shift tokens to be dealt in",
				layout.font(14.0),
				TEXT_DIM,
				Align2::CENTER_CENTER,
			));
		}

		if layout.portrait {
			let my_seat = usize::from(view.you);
			let me = &view.players[my_seat];
			let my_token_slots = own_token_slots(view);
			let chip_animating = self.chip_flights.iter().any(|flight| flight.seat == view.you);
			let (shown_chips, shown_pot) = animated_chip_counts(
				me.chips,
				me.hand_pot,
				chip_animating,
			);
			if let Some((hand_center, pot_center, _)) = layout.portrait_chip_tiles(view.you) {
				draw_compact_chip_tiles(
					shapes,
					texts,
					layout,
					(hand_center, pot_center),
					PORTRAIT_OWN_CHIP_TILE_SIZE,
					shown_chips,
					shown_pot,
					9.0,
				);
			}
			draw_compact_token_row(
				shapes,
				texts,
				layout,
				layout.own_tokens_center,
				my_token_slots,
				27.0,
				11.5,
				7.4,
			);
			let mut tags: Vec<&str> = Vec::new();
			if me.in_stand {
				tags.push("STAND");
			}
			if view.effects.immune.get(my_seat).copied().unwrap_or(false) {
				tags.push("IMMUNE");
			}
			if view.effects.embargoed.get(my_seat).copied().unwrap_or(false) {
				tags.push("EMBARGOED");
			}
			if view.turn_free_draw {
				tags.push("FREE DRAW");
			}
			let (label, color) = if tags.is_empty() {
				("You".to_string(), CREAM)
			} else {
				(tags.join(" - "), GOLD)
			};
			let is_first = view.starting_player == view.you;
			let label_x = if is_first { 243.0 } else { 227.0 };
			texts.push(SceneText::new(
				layout.map([label_x, layout.own_chips_center[1]]),
				label,
				layout.font(9.5),
				color,
				Align2::CENTER_CENTER,
			));
			if is_first {
				draw_first_pill(
					shapes,
					texts,
					layout,
					[142.0, layout.own_chips_center[1]],
				);
			}
		}

		// Dice displayed over the centre during dice choices.
		let dice_panel = if layout.portrait { [132.0, 78.0] } else { [170.0, 104.0] };
		let die_base = if layout.portrait { 44.0 } else { 58.0 };
		let die_offset = if layout.portrait { 28.0 } else { 36.0 };
		let die_label_y = if layout.portrait { 30.0 } else { 40.0 };
		match &view.phase {
			ViewPhase::Reveal => {
				if let Some(offer) = view.dice_offer {
					let c = layout.map(layout.dice_center);
					shapes.push(Shape::rect(c, [
						layout.sc(dice_panel[0]),
						layout.sc(dice_panel[1]),
					], layout.sc(16.0), PANEL.with_alpha(0.94)));
					let die_size = layout.sc(die_base) * pop;
					draw_roll_die(
						shapes,
						layout,
						pulse,
						[c[0] - layout.sc(die_offset), c[1]],
						die_size,
						offer.dice[0],
					);
					draw_roll_die(
						shapes,
						layout,
						pulse,
						[c[0] + layout.sc(die_offset), c[1]],
						die_size,
						offer.dice[1],
					);
					let chooser = (
						seats.get(usize::from(offer.player)).map(|info| info.name.clone()).unwrap_or_default()
					);
					texts.push(SceneText::new([c[0], c[1] + layout.sc(die_label_y)], format!(
						"{chooser}: Imposter roll ({})",
						offer.family.name(),
					), layout.font(11.0), CREAM, Align2::CENTER_CENTER));
				}
			}
			ViewPhase::TokenRoll { dice, .. } => {
				let c = layout.map(layout.dice_center);
				shapes.push(Shape::rect(c, [
					layout.sc(dice_panel[0]),
					layout.sc(dice_panel[1]),
				], layout.sc(16.0), PANEL.with_alpha(0.94)));
				let die_size = layout.sc(die_base) * pop;
				draw_roll_die(
					shapes,
					layout,
					pulse,
					[c[0] - layout.sc(die_offset), c[1]],
					die_size,
					dice[0],
				);
				draw_roll_die(
					shapes,
					layout,
					pulse,
					[c[0] + layout.sc(die_offset), c[1]],
					die_size,
					dice[1],
				);
				texts.push(SceneText::new([
					c[0],
					c[1] + layout.sc(die_label_y),
				], "Prime Sabacc roll", layout.font(11.0), CREAM, Align2::CENTER_CENTER));
			}
			_ => {}
		}

		for flight in &self.card_flights {
			draw_card_flight(
				shapes,
				texts,
				layout,
				&self.outlines,
				pulse,
				ui_scale,
				now,
				flight,
				style,
			);
		}
		for flight in &self.chip_flights {
			draw_chip_flight(shapes, layout, now, flight);
		}
		if let Some(fx) = &self.token_fx {
			draw_token_fx(shapes, texts, layout, now, fx);
		}
		if let Some(started) = self.global_impact {
			draw_global_impact(shapes, layout, now, started);
		}
	}

	fn advance_token_fx(&mut self, now: Instant, view: &PlayerView) {
		if let Some(event) = &view.last_token_play {
			if event.seq != self.seen_token_seq {
				self.seen_token_seq = event.seq;
				self.token_fx = Some(TokenFx {
					seq: event.seq,
					token: event.token,
					actor: event.actor,
					destinations: token_fx_destinations(event),
					started: now,
					fly_started: None,
					impact_started: None,
					prime_pending: (
						event.token == ShiftToken::PrimeSabacc && event.prime_value.is_none()
					),
				});
			} else if let Some(fx) = &mut self.token_fx {
				if fx.seq == event.seq && fx.prime_pending && event.prime_value.is_some() {
					fx.prime_pending = false;
					fx.fly_started = Some(now);
				}
			}
		}
		let mut launched: Vec<TokenFxAnchor> = Vec::new();
		if let Some(fx) = &mut self.token_fx {
			if fx.fly_started.is_none() && !fx.prime_pending {
				let hold = TOKEN_REVEAL_SECONDS + TOKEN_HOLD_SECONDS;
				if now.duration_since(fx.started).as_secs_f32() >= hold {
					fx.fly_started = Some(now);
				}
			}
			if let Some(fly_started) = fx.fly_started {
				let arrived = (
					fx.impact_started.is_none()
					&& now.duration_since(fly_started).as_secs_f32() >= outline::OUTLINE_SECONDS
				);
				if arrived {
					fx.impact_started = Some(now);
					launched = fx.destinations.clone();
				}
			}
		}
		for destination in launched {
			match destination {
				TokenFxAnchor::Player(seat) => {
					self.token_impacts[usize::from(seat).min(3)] = Some(now);
				}
				TokenFxAnchor::Global => {
					self.global_impact = Some(now);
				}
			}
		}
		let finished = (
			self
			. token_fx
			. as_ref()
			. and_then(|fx| fx.impact_started)
			. map(|started| now.duration_since(started).as_secs_f32() >= TOKEN_IMPACT_SECONDS)
			. unwrap_or(false)
		);
		if finished {
			self.token_fx = None;
		}
		for impact in &mut self.token_impacts {
			if let Some(started) = impact {
				if now.duration_since(*started).as_secs_f32() >= TOKEN_IMPACT_SECONDS {
					*impact = None;
				}
			}
		}
		if let Some(started) = self.global_impact {
			if now.duration_since(started).as_secs_f32() >= TOKEN_IMPACT_SECONDS {
				self.global_impact = None;
			}
		}
	}

	fn token_impact_strength(&self, seat: usize, now: Instant) -> f32 {
		self
		. token_impacts[seat.min(3)]
		. map(|started| {
			let elapsed = now.duration_since(started).as_secs_f32();
			let progress = (elapsed / TOKEN_IMPACT_SECONDS).clamp(0.0, 1.0);
			(1.0 - outline::smoothstep(progress)) * 0.9
		})
		. unwrap_or(0.0)
	}

	fn advance_pile_hover(&mut self, now: Instant, hovered: Option<usize>) {
		let dt = (
			self
			. hover_frame
			. map(|previous| now.duration_since(previous).as_secs_f32().min(0.05))
			. unwrap_or(0.0)
		);
		self.hover_frame = Some(now);
		let step = dt / HOVER_SECONDS;
		for (index, progress) in self.pile_hover.iter_mut().enumerate() {
			let target = if hovered == Some(index) { 1.0 } else { 0.0 };
			*progress = advance_toward(*progress, target, step);
		}
	}

	fn advance_card_hover(&mut self, now: Instant, hovered: Option<usize>) {
		let dt = (
			self
			. card_hover_frame
			. map(|previous| now.duration_since(previous).as_secs_f32().min(0.05))
			. unwrap_or(0.0)
		);
		self.card_hover_frame = Some(now);
		let step = dt / HOVER_SECONDS;
		for (slot, progress) in self.card_hover.iter_mut().enumerate() {
			let target = if hovered == Some(slot) { 1.0 } else { 0.0 };
			*progress = advance_toward(*progress, target, step);
		}
	}

	fn advance_chip_flights(&mut self, now: Instant, view: &PlayerView) -> [bool; 4] {
		let count = view.players.len().min(4);
		let mut current = [(0u8, 0u8); 4];
		for (index, player) in view.players.iter().enumerate().take(count) {
			current[index] = (player.chips, player.hand_pot);
		}
		let mut paid = [false; 4];
		if let Some(previous) = self.last_chip_state {
			for index in 0..count {
				let (old_chips, old_pot) = previous[index];
				let (new_chips, new_pot) = current[index];
				if (
					old_chips == new_chips.saturating_add(1)
					&& new_pot == old_pot.saturating_add(1)
				) {
					paid[index] = true;
					self.chip_flights.push(ChipFlight { seat: index as PlayerId, started: now });
				}
			}
		}
		self.last_chip_state = Some(current);
		self
		. chip_flights
		. retain(|flight| flight_progress(flight.started, now) < 1.0);
		paid
	}

	fn advance_opponent_discards(&mut self, now: Instant, view: &PlayerView, paid: &[bool; 4]) {
		let current = match &view.phase {
			ViewPhase::Discard { family, source } => {
				view
				. active
				. filter(|seat| *seat != view.you)
				. map(|seat| OpponentDiscardWatch {
					seat,
					family: *family,
					source: *source,
					drawn: if source.kind == PileKind::Discard { view.pending_draw } else { None },
				})
			}
			_ => None,
		};
		let same = match (&self.opponent_discard_watch, &current) {
			(Some(old), Some(new)) => {
				old.seat == new.seat
				&& old.family == new.family
				&& old.source == new.source
			}
			(None, None) => true,
			_ => false,
		};
		if !same {
			if let Some(old) = self.opponent_discard_watch.take() {
				self
				. card_flights
				. retain(|flight| {
					!matches!(flight.to, CardSlot::OpponentOutside { seat, .. } if seat == old.seat)
				});
				if let Some(card) = view.piles.family(old.family).discard_top {
					let drawn_discarded = (
						old.source.kind == PileKind::Discard && old.drawn == Some(card)
					);
					let from_outside = old.source.kind == PileKind::Draw || drawn_discarded;
					let discard_source = PileSource { family: old.family, kind: PileKind::Discard };
					self.card_flights.push(CardFlight {
						card,
						from: if from_outside {
							CardSlot::OpponentOutside { seat: old.seat, family: old.family }
						} else {
							CardSlot::OpponentInside { seat: old.seat, family: old.family }
						},
						to: CardSlot::Pile(discard_source),
						from_face_up: true,
						to_face_up: true,
						fade_out: true,
						arc: 18.0,
						delay: 0.0,
						outline: FlightOutline::None,
						started: now,
					});
					if old.source.kind == PileKind::Discard {
						if let Some(drawn) = old.drawn {
							if drawn != card {
								self.card_flights.push(CardFlight {
									card: drawn,
									from: CardSlot::OpponentOutside {
										seat: old.seat,
										family: old.family,
									},
									to: CardSlot::OpponentInside {
										seat: old.seat,
										family: old.family,
									},
									from_face_up: true,
									to_face_up: false,
									fade_out: false,
									arc: 4.0,
									delay: 0.0,
									outline: FlightOutline::None,
									started: now,
								});
							}
						}
					}
				}
			}
			if let Some(new) = current {
				let face_up = new.source.kind == PileKind::Discard;
				let card = if face_up {
					new.drawn.unwrap_or(Card::new(new.family, CardKind::Number(1)))
				} else {
					Card::new(new.family, CardKind::Number(1))
				};
				self.card_flights.push(CardFlight {
					card,
					from: CardSlot::Pile(new.source),
					to: CardSlot::OpponentOutside { seat: new.seat, family: new.family },
					from_face_up: face_up,
					to_face_up: face_up,
					fade_out: false,
					arc: 22.0,
					delay: if paid[usize::from(new.seat)] {
						CHIP_FLIGHT_SECONDS
					} else {
						0.0
					},
					outline: FlightOutline::None,
					started: now,
				});
				self.opponent_discard_watch = Some(new);
			}
		}
	}

	fn pile_hover_callout(&self, ctx: &Context, layout: &Layout, view: &PlayerView) {
		for (index, progress) in self.pile_hover.iter().enumerate() {
			let eased = outline::smoothstep(*progress);
			if eased <= 0.01 {
				continue;
			}
			let slot = &layout.piles[index];
			let center = layout.map(slot.center);
			let anchor = [
				center[0],
				center[1] - layout.sc(slot.half[1]) - layout.sc(18.0) + layout.sc(6.0) * (1.0 - eased),
			];
			let font = layout.font(12.5).max(10.0);
			let text = pile_hover_label(index, view.turn_free_draw);
			let alpha = eased.clamp(0.0, 1.0);
			let fill = Color32::from_rgba_unmultiplied(22, 26, 40, (245.0 * alpha) as u8);
			let stroke = c32(GOLD.with_alpha(0.75 * alpha));
			egui::Area::new(egui::Id::unique(("pile_hover_tip", index)))
			. order(egui::Order::Tooltip)
			. fixed_pos(egui::pos2(anchor[0], anchor[1]))
			. pivot(Align2::CENTER_BOTTOM)
			. interactable(false)
			. show(ctx, |ui| {
				egui::Frame::new()
				. fill(fill)
				. stroke(egui::Stroke::new(1.0, stroke))
				. corner_radius(egui::CornerRadius::same(9))
				. inner_margin(egui::Margin::symmetric(10, 5))
				. show(ui, |ui| {
					ui.label(RichText::new(text).size(font).color(c32(CREAM.with_alpha(alpha))));
				});
			});
		}
	}

	fn discard_hover_callout(&self, ctx: &Context, layout: &Layout, view: &PlayerView) {
		let family = match &view.phase {
			ViewPhase::Discard { family, .. } => *family,
			_ => return,
		};
		let Some(drawn) = view.pending_draw else {
			return;
		};
		let Some(hand) = view.your_hand else {
			return;
		};
		let targets = [
			(family.index(), layout.hand_center(family), hand[family.index()]),
			(2, layout.outside_hand_center(family), drawn),
		];
		for (slot, center, card) in targets {
			let eased = outline::smoothstep(self.card_hover[slot]);
			if eased <= 0.01 {
				continue;
			}
			let lift_y = (
				layout.sc(HAND_CARD_BASE_SIZE[1] * 0.5) + layout.sc(18.0) - layout.sc(6.0) * (1.0 - eased)
			);
			let anchor = [center[0], center[1] - lift_y];
			let font = layout.font(12.5).max(10.0);
			let verb = if layout.touch { "Tap" } else { "Click" };
			let text = format!("{verb} to discard {}", card_name(&card));
			let alpha = eased.clamp(0.0, 1.0);
			let fill = Color32::from_rgba_unmultiplied(22, 26, 40, (245.0 * alpha) as u8);
			let stroke = c32(GOLD.with_alpha(0.75 * alpha));
			egui::Area::new(egui::Id::unique(("discard_hover_tip", slot)))
			. order(egui::Order::Tooltip)
			. fixed_pos(egui::pos2(anchor[0], anchor[1]))
			. pivot(Align2::CENTER_BOTTOM)
			. interactable(false)
			. show(ctx, |ui| {
				egui::Frame::new()
				. fill(fill)
				. stroke(egui::Stroke::new(1.0, stroke))
				. corner_radius(egui::CornerRadius::same(9))
				. inner_margin(egui::Margin::symmetric(10, 5))
				. show(ui, |ui| {
					ui.label(RichText::new(text).size(font).color(c32(CREAM.with_alpha(alpha))));
				});
			});
		}
	}

	fn handle_pile_click(&mut self, ctx: &Context, layout: &Layout, view: &PlayerView) {
		let Some(pos) = click_pointer(ctx) else {
			return;
		};
		if ctx.egui_wants_pointer_input() {
			return;
		}
		for (index, slot) in layout.piles.iter().enumerate() {
			if layout.pile_hit(slot, pos) {
				let source = pile_source(index);
				if legal_pile(view, source) {
					self.session.send(Action::Draw { source });
				}
				return;
			}
		}
	}

	fn handle_discard_click(&mut self, ctx: &Context, layout: &Layout, view: &PlayerView, now: Instant) {
		if self.pending_discard.is_some() {
			return;
		}
		let Some(pos) = click_pointer(ctx) else {
			return;
		};
		if ctx.egui_wants_pointer_input() {
			return;
		}
		let Some(slot) = discard_hover_slot(layout, view, pos) else {
			return;
		};
		let family = match &view.phase {
			ViewPhase::Discard { family, .. } => *family,
			_ => return,
		};
		let Some(drawn) = view.pending_draw else {
			return;
		};
		let Some(hand) = view.your_hand else {
			return;
		};
		let pick = if slot == 2 { DiscardPick::Drawn } else { DiscardPick::FromHand };
		let action = Action::Discard { pick };
		if !view.legal.contains(&action) {
			return;
		}
		self.session.send(action);
		self.pending_discard = Some(PendingDiscard {
			pick,
			family,
			old_card: hand[family.index()],
			drawn_card: drawn,
			sent: now,
		});
	}

	fn handle_token_tap(&mut self, ctx: &Context, layout: &Layout, view: &PlayerView) {
		if !layout.touch {
			return;
		}
		let Some(pos) = click_pointer(ctx) else {
			return;
		};
		// The portrait action area's egui layer covers the bottom HUD row where own
		// tokens are drawn, so egui_wants_pointer_input() would reject valid token taps.
		let tapped = token_hit_at(layout, view, pos).map(|hit| TokenTipTarget {
			seat: hit.seat,
			token: hit.token,
		});
		self.pinned_token_tip = toggled_token_tip(self.pinned_token_tip, tapped);
	}

	fn token_tooltip_callout(&self, ctx: &Context, layout: &Layout, view: &PlayerView) {
		let hovered = if layout.touch {
			None
		} else {
			ctx
			. input(|input| input.pointer.hover_pos())
			. filter(|_| !ctx.egui_wants_pointer_input())
			. and_then(|pos| token_hit_at(layout, view, [pos.x, pos.y]))
		};
		let hit = match hovered {
			Some(hit) => Some(hit),
			None => self.pinned_token_tip.and_then(|target| {
				visible_token_hits(layout, view)
				. into_iter()
				. find(|hit| hit.seat == target.seat && hit.token == target.token)
			}),
		};
		let Some(hit) = hit else {
			return;
		};
		let max_width = (layout.w - 16.0).clamp(160.0, 260.0);
		let half_width = max_width * 0.5 + 8.0;
		let anchor_x = if layout.w > max_width + 16.0 {
			hit.center[0].clamp(half_width, layout.w - half_width)
		} else {
			layout.w * 0.5
		};
		let below = hit.center[1] < layout.h * 0.5;
		let anchor_y = if below {
			hit.center[1] + hit.half[1] + 10.0
		} else {
			hit.center[1] - hit.half[1] - 10.0
		};
		let pivot = if below { Align2::CENTER_TOP } else { Align2::CENTER_BOTTOM };
		let font = layout.font(13.0).max(if layout.touch { 12.0 } else { 10.5 });
		let small = layout.font(11.0).max(if layout.touch { 11.0 } else { 9.5 });
		egui::Area::new(egui::Id::unique("token_hover_tip"))
		. order(egui::Order::Tooltip)
		. fixed_pos(egui::pos2(anchor_x, anchor_y))
		. pivot(pivot)
		. interactable(false)
		. show(ctx, |ui| {
			ui.set_max_width(max_width);
			egui::Frame::new()
			. fill(Color32::from_rgba_unmultiplied(22, 26, 40, 245))
			. stroke(egui::Stroke::new(1.0, c32(GOLD.with_alpha(0.75))))
			. corner_radius(egui::CornerRadius::same(9))
			. inner_margin(egui::Margin::symmetric(12, 8))
			. show(ui, |ui| {
				ui.label(
					RichText::new(format!("{} ({})", hit.token.name(), hit.token.kind().name()))
					. size(font)
					. strong()
					. color(c32(GOLD)),
				);
				ui.add_space(2.0);
				ui.add(
					egui::Label::new(RichText::new(hit.token.description()).size(small).color(c32(CREAM)))
					. wrap(),
				);
			});
		});
	}

	// ---- HUD ---------------------------------------------------------------------

	fn top_bar(&mut self, ctx: &Context, layout: &Layout, view: &PlayerView, card_style: &mut CardStyle) {
		let s = layout.s;
		let insets = layout.viewport.insets;
		let [offset_x, _] = layout.viewport.content_center_offset();
		let phase_text = match &view.phase {
			ViewPhase::TokenPick => "TOKEN DRAFT".to_string(),
			ViewPhase::Turn => {
				let turns = (
					view
					. active
					. and_then(|id| view.players.get(usize::from(id)))
					. map(|player| player.turns_taken + 1)
					. unwrap_or(1)
				);
				format!("ROUND {}  TURN {}/3", view.round.max(1), turns.min(3))
			}
			ViewPhase::Discard { .. } => format!("ROUND {}  DISCARD", view.round),
			ViewPhase::TokenRoll { .. } => format!("ROUND {}  PRIME SABACC", view.round),
			ViewPhase::Reveal => format!("ROUND {}  REVEAL", view.round),
			ViewPhase::RoundEnd => format!("ROUND {}  SCORED", view.round),
			ViewPhase::GameOver => "GAME OVER".to_string(),
		};
		let font = layout.font(15.0).max(if layout.touch { 12.5 } else { 11.0 });
		if layout.portrait {
			let width = (layout.viewport.content_size()[0] - 20.0).max(200.0);
			let button_font = layout.font(13.0).max(if layout.touch { 11.5 } else { 10.0 });
			let button_height = layout.viewport.button_height(button_font);
			egui::Area::new(egui::Id::unique("table_top"))
			. order(egui::Order::Middle)
			. anchor(Align2::CENTER_TOP, [offset_x, insets.top + 6.0])
			. show(ctx, |ui| {
				ui.set_width(width);
				ui.horizontal_wrapped(|ui| {
					ui.add(
						egui::Label::new(RichText::new(&phase_text).size(font).strong().color(c32(GOLD)))
						. wrap_mode(egui::TextWrapMode::Extend),
					);
				});
				ui.add_space(4.0);
				let gap = 6.0;
				let button_width = ((width - gap * 2.0) / 3.0).max(72.0);
				ui.horizontal(|ui| {
					ui.spacing_mut().item_spacing.x = gap;
					let style_label = match *card_style {
						CardStyle::Reference => "Cards: Ref",
						CardStyle::Legible => "Cards: Legible",
					};
					let style_color = if layout.touch { c32(CREAM) } else { c32(GOLD) };
					if (
						ui
						. add(
							egui::Button::new(RichText::new(style_label).size(button_font).color(style_color))
							. min_size(egui::vec2(button_width, button_height)),
						)
						. clicked()
					) {
						*card_style = match *card_style {
							CardStyle::Reference => CardStyle::Legible,
							CardStyle::Legible => CardStyle::Reference,
						};
					}
					if (
						ui
						. add(
							egui::Button::new(RichText::new("Rules").size(button_font))
							. min_size(egui::vec2(button_width, button_height)),
						)
						. clicked()
					) {
						if self.show_rules {
							self.close_overlay(OverlayKind::Rules);
						} else {
							self.open_overlay(OverlayKind::Rules);
						}
					}
					if (
						ui
						. add(
							egui::Button::new(RichText::new("Leave").size(button_font))
							. min_size(egui::vec2(button_width, button_height)),
						)
						. clicked()
					) {
						self.request_leave();
					}
				});
			});
			return;
		}
		let mut top_left = (
			egui::Area::new(egui::Id::unique("table_top_left"))
			. order(egui::Order::Middle)
		);
		top_left = if layout.compact {
			top_left.anchor(Align2::LEFT_TOP, [10.0 + insets.left, 6.0 + insets.top])
		} else {
			top_left.fixed_pos(layout.map([16.0, 10.0]))
		};
		top_left.show(ctx, |ui| {
			ui
			. add(
				egui::Label::new(RichText::new(phase_text).size(font).strong().color(c32(GOLD)))
				. wrap_mode(egui::TextWrapMode::Extend),
			);
		});
		let button_font = layout.font(13.0).max(if layout.touch { 12.5 } else { 10.0 });
		let button_height = layout.top_button_height();
		let mut top_right = (
			egui::Area::new(egui::Id::unique("table_top_right"))
			. order(egui::Order::Middle)
		);
		top_right = if layout.compact {
			top_right.anchor(
				Align2::RIGHT_TOP,
				[-10.0 - insets.right, 6.0 + insets.top],
			)
		} else {
			top_right.anchor(Align2::RIGHT_TOP, [-10.0 * s, 8.0 * s])
		};
		top_right.show(ctx, |ui| {
			ui.horizontal(|ui| {
				let style_label = match *card_style {
					CardStyle::Reference => "Cards: Reference",
					CardStyle::Legible => "Cards: Legible",
				};
				let button = |label: &str| {
					let button = egui::Button::new(RichText::new(label.to_string()).size(button_font));
					if button_height > 0.0 {
						button.min_size(egui::vec2(0.0, button_height))
					} else {
						button
					}
				};
				if ui.add(button(style_label)).clicked() {
					*card_style = match *card_style {
						CardStyle::Reference => CardStyle::Legible,
						CardStyle::Legible => CardStyle::Reference,
					};
				}
				if ui.add(button("Rules")).clicked() {
					if self.show_rules {
						self.close_overlay(OverlayKind::Rules);
					} else {
						self.open_overlay(OverlayKind::Rules);
					}
				}
				if ui.add(button("Leave")).clicked() {
					self.request_leave();
				}
			});
		});
	}

	fn effects_strip(&self, ctx: &Context, layout: &Layout, view: &PlayerView) {
		let mut pills: Vec<String> = Vec::new();
		let effects = &view.effects;
		if effects.markdown {
			pills.push("Markdown".to_string());
		}
		if effects.cook_books {
			pills.push("Cook the Books".to_string());
		}
		if effects.major_fraud {
			pills.push("Major Fraud".to_string());
		}
		if let Some(value) = effects.prime_sabacc {
			pills.push(format!("Prime {value}/{value}"));
		}
		for (index, immune) in effects.immune.iter().enumerate() {
			if *immune {
				pills.push(format!("Immune: {}", seat_label(view, index as u8)));
			}
		}
		for (index, embargoed) in effects.embargoed.iter().enumerate() {
			if *embargoed {
				pills.push(format!("Embargo: {}", seat_label(view, index as u8)));
			}
		}
		if view.config.early_reveal_on_all_stand {
			pills.push(format!("Early reveal ({}/{})", view.consecutive_stands, view.players.len()));
		}
		if pills.is_empty() {
			return;
		}
		let font = layout.font(12.5).max(if layout.touch { 11.5 } else { 10.0 });
		let max_width = (layout.viewport.content_size()[0] - 24.0).max(160.0);
		let insets = layout.viewport.insets;
		let [offset_x, _] = layout.viewport.content_center_offset();
		let offset_y = if layout.portrait {
			insets.top + if layout.touch { 80.0 } else { 58.0 }
		} else if layout.compact {
			insets.top + if layout.touch { 54.0 } else { 40.0 }
		} else {
			8.0 * layout.s
		};
		egui::Area::new(egui::Id::unique("table_effects"))
		. order(egui::Order::Middle)
		. anchor(Align2::CENTER_TOP, [offset_x, offset_y])
		. show(ctx, |ui| {
			ui.set_max_width(max_width);
			ui.horizontal_wrapped(|ui| {
				ui.spacing_mut().item_spacing.x = 6.0;
				for pill in &pills {
					egui::Frame::new()
					. fill(Color32::from_rgba_unmultiplied(58, 44, 22, 230))
					. stroke(egui::Stroke::new(1.0, c32(GOLD_SOFT)))
					. corner_radius(egui::CornerRadius::same(9))
					. inner_margin(egui::Margin::symmetric(8, 3))
					. show(ui, |ui| {
						ui
						. add(
							egui::Label::new(RichText::new(pill).size(font).color(c32(GOLD)))
							. wrap_mode(egui::TextWrapMode::Extend),
						);
					});
				}
			});
		});
	}

	fn action_banner(
		&self,
		ctx: &Context,
		layout: &Layout,
		view: &PlayerView,
		seats: &[SeatDisplay],
		now: Instant,
	) {
		let Some(banner) = &self.session.banner else {
			return;
		};
		let text = banner_text(&banner.line, view, seats);
		let progress = (
			self
			. banner_anim
			. map(|started| (
				now
				. duration_since(started)
				. as_secs_f32() / BANNER_FADE_SECONDS
			).clamp(0.0, 1.0))
			. unwrap_or(1.0)
		);
		let eased = outline::smoothstep(progress);
		let center = layout.map(layout.banner_center);
		let slide = (1.0 - eased) * layout.sc(5.0);
		let offset = [
			center[0] - layout.w * 0.5,
			center[1] + slide - layout.h * 0.5,
		];
		let font = layout.font(14.0).max(10.5);
		let fill = Color32::from_rgba_unmultiplied(20, 23, 34, (228.0 * eased) as u8);
		let stroke = c32(GOLD_SOFT.with_alpha(0.9 * eased));
		let text_color = c32(CREAM.with_alpha(0.35 + 0.65 * eased));
		egui::Area::new(egui::Id::unique("table_action_banner"))
		. order(egui::Order::Middle)
		. anchor(Align2::CENTER_CENTER, offset)
		. interactable(false)
		. show(ctx, |ui| {
			egui::Frame::new()
			. fill(fill)
			. stroke(egui::Stroke::new(1.0, stroke))
			. corner_radius(egui::CornerRadius::same(12))
			. inner_margin(egui::Margin::symmetric(14, 6))
			. show(ui, |ui| {
				ui.add(
					egui::Label::new(RichText::new(text).size(font).strong().color(text_color))
					. wrap_mode(egui::TextWrapMode::Extend),
				);
			});
		});
	}

	fn portrait_action_area(
		&mut self,
		ctx: &Context,
		layout: &Layout,
		view: &PlayerView,
		seats: &[SeatDisplay],
	) {
		let connected = self.session.is_connected();
		let my_turn = view.active == Some(view.you) && connected;
		let can_stand = view.legal.contains(&Action::Stand);
		let can_token = (
			my_turn
			&& !view.turn_token_played
			&& view.legal.iter().any(|action| matches!(action, Action::PlayToken { .. }))
		);
		let insets = layout.viewport.insets;
		let [offset_x, _] = layout.viewport.content_center_offset();
		let width = (layout.viewport.content_size()[0] - 20.0).max(200.0);
		let font = layout.font(14.0).max(if layout.touch { 13.0 } else { 11.0 });
		let small = layout.font(11.5).max(if layout.touch { 11.5 } else { 10.0 });
		let button_height = if layout.touch { 48.0 } else { 36.0 };
		let mut open_tokens = false;
		egui::Area::new(egui::Id::unique("table_actions"))
		. order(egui::Order::Middle)
		. anchor(Align2::CENTER_BOTTOM, [offset_x, -8.0 - insets.bottom])
		. show(ctx, |ui| {
			ui.set_width(width);
			let hud_height = if layout.touch {
				PORTRAIT_HUD_HEIGHT_TOUCH
			} else {
				PORTRAIT_HUD_HEIGHT_DESKTOP
			};
			ui.add_space(hud_height);
			let hint = if !connected {
				"Wait for the connection or leave the table.".to_string()
			} else if view.phase == ViewPhase::Turn && view.active == Some(view.you) {
				if can_token {
					"Play a shift token, tap a lit pile to draw, or Stand.".to_string()
				} else {
					"Tap a lit pile to draw, or Stand.".to_string()
				}
			} else if view.active == Some(view.you) {
				let verb = if layout.touch { "Tap" } else { "Click" };
				match &view.phase {
					ViewPhase::Discard { family, .. } => format!(
						"{verb} either outlined {} card to discard it.",
						family.name(),
					),
					ViewPhase::TokenRoll { token, .. } => format!("Choose a die for {}.", token.name()),
					ViewPhase::Reveal => "Choose a die value for your Imposter.".to_string(),
					_ => String::new(),
				}
			} else if let Some(active) = view.active {
				format!("Waiting for {}...", seat_label_full(view, seats, active))
			} else {
				String::new()
			};
			ui.add(egui::Label::new(RichText::new(hint).size(small).color(c32(TEXT_DIM))).wrap());
			ui.add_space(4.0);
			ui.horizontal(|ui| {
				ui.spacing_mut().item_spacing.x = 8.0;
				let button_width = ((width - 8.0) * 0.5).max(90.0);
				let token_label = format!("Shift Tokens ({})", view.your_tokens.len());
				if (
					ui
					. add_enabled(
						connected,
						egui::Button::new(RichText::new(token_label).size(font).color(c32(GOLD)))
						. min_size(egui::vec2(button_width, button_height)),
					)
					. clicked()
				) {
					open_tokens = true;
				}
				if (
					ui
					. add_enabled(
						can_stand,
						egui::Button::new(RichText::new("Stand").size(font))
						. min_size(egui::vec2(button_width, button_height)),
					)
					. clicked()
				) {
					self.session.send(Action::Stand);
				}
			});
		});
		if open_tokens {
			if self.token_panel {
				self.close_overlay(OverlayKind::TokenPanel);
			} else {
				self.open_overlay(OverlayKind::TokenPanel);
			}
		}
	}

	fn action_area(&mut self, ctx: &Context, layout: &Layout, view: &PlayerView, seats: &[SeatDisplay]) {
		if layout.portrait {
			self.portrait_action_area(ctx, layout, view, seats);
			return;
		}
		let s = layout.s;
		let connected = self.session.is_connected();
		let my_turn = view.active == Some(view.you) && connected;
		let can_stand = view.legal.contains(&Action::Stand);
		let can_token = (
			my_turn
			&& !view.turn_token_played
			&& view.legal.iter().any(|action| matches!(action, Action::PlayToken { .. }))
		);
		let width = layout.action_width();
		let font = layout.font(14.0).max(if layout.touch { 12.5 } else { 10.0 });
		let hint_font = layout.font(12.0).max(if layout.touch { 11.5 } else { 10.0 });
		let button_height = layout.action_button_height();
		let spacing = if layout.touch { 8.0 } else { 8.0 * s };
		let mut area = (
			egui::Area::new(egui::Id::unique("table_actions"))
			. order(egui::Order::Middle)
		);
		area = if layout.compact {
			let insets = layout.viewport.insets;
			area.anchor(Align2::RIGHT_BOTTOM, [-12.0 - insets.right, -10.0 - insets.bottom])
		} else {
			area.fixed_pos(layout.map([768.0, 438.0]))
		};
		let mut open_tokens = false;
		area.show(ctx, |ui| {
			ui.set_width(width);
			ui.spacing_mut().item_spacing = egui::vec2(0.0, spacing);
			let token_label = format!("Shift Tokens ({})", view.your_tokens.len());
			if (
				ui
				. add_enabled(
					connected,
					egui::Button::new(RichText::new(token_label).size(font).color(c32(GOLD)))
					. min_size(egui::vec2(width, button_height)),
				)
				. clicked()
			) {
				open_tokens = true;
			}
			if (
				ui
				. add_enabled(
					can_stand,
					egui::Button::new(RichText::new("Stand").size(font))
					. min_size(egui::vec2(width, button_height)),
				)
				. clicked()
			) {
				self.session.send(Action::Stand);
			}
			ui.add_space(if layout.touch { 4.0 } else { 2.0 * s });
			let hint = if !connected {
				"Wait for the connection or leave the table.".to_string()
			} else if view.phase == ViewPhase::Turn && view.active == Some(view.you) {
				if can_token {
					"Play a shift token, tap a lit pile to draw, or Stand.".to_string()
				} else {
					"Tap a lit pile to draw, or Stand.".to_string()
				}
			} else if view.active == Some(view.you) {
				let verb = if layout.touch { "Tap" } else { "Click" };
				match &view.phase {
					ViewPhase::Discard { family, .. } => format!(
						"{verb} either outlined {} card to discard it.",
						family.name(),
					),
					ViewPhase::TokenRoll { token, .. } => format!("Choose a die for {}.", token.name()),
					ViewPhase::Reveal => "Choose a die value for your Imposter.".to_string(),
					_ => String::new(),
				}
			} else if let Some(active) = view.active {
				format!("Waiting for {}...", seat_label_full(view, seats, active))
			} else {
				String::new()
			};
			ui.add(egui::Label::new(RichText::new(hint).size(hint_font).color(c32(TEXT_DIM))).wrap());
		});
		if open_tokens {
			if self.token_panel {
				self.close_overlay(OverlayKind::TokenPanel);
			} else {
				self.open_overlay(OverlayKind::TokenPanel);
			}
		}
	}

	fn status_banner(&mut self, ctx: &Context, layout: &Layout) {
		let Some(status) = self.session.status.clone() else {
			return;
		};
		let font = layout.font(13.0).max(if layout.touch { 12.0 } else { 10.5 });
		let show_menu = !self.session.is_connected();
		let [offset_x, _] = layout.viewport.content_center_offset();
		let offset_y = if layout.portrait {
			layout.viewport.insets.top + if layout.touch { 108.0 } else { 84.0 }
		} else if layout.compact {
			layout.viewport.insets.top + if layout.touch { 56.0 } else { 40.0 }
		} else {
			42.0 * layout.s
		};
		egui::Area::new(egui::Id::unique("table_status"))
		. order(egui::Order::Foreground)
		. anchor(Align2::CENTER_TOP, [offset_x, offset_y])
		. show(ctx, |ui| {
			egui::Frame::new()
			. fill(Color32::from_rgba_unmultiplied(40, 22, 22, 245))
			. stroke(egui::Stroke::new(1.0, c32(DANGER)))
			. corner_radius(egui::CornerRadius::same(10))
			. inner_margin(egui::Margin::symmetric(12, 6))
			. show(ui, |ui| {
				ui.horizontal(|ui| {
					ui.label(RichText::new(status.clone()).size(font).color(c32(CREAM)));
					if show_menu && ui.add(ui::button("Main menu", font, layout.viewport)).clicked() {
						self.leave_requested = true;
					}
				});
			});
		});
	}

	/// Host-only controls for seats whose human player dropped: hand the seat to a bot so the table never stalls.
	fn host_takeover_buttons(&self, ctx: &Context, layout: &Layout, seats: &[SeatDisplay]) {
		let TableKind::Host(handle) = &self.session.kind else {
			return;
		};
		let offline: Vec<(usize, &SeatDisplay)> = (
			seats
			. iter()
			. enumerate()
			. skip(1)
			. filter(|(_, seat)| !seat.is_bot && !seat.connected)
			. collect()
		);
		if offline.is_empty() {
			return;
		}
		let font = layout.font(12.0).max(if layout.touch { 11.5 } else { 10.0 });
		let offset = if layout.portrait {
			let insets = layout.viewport.insets;
			[10.0 + insets.left, insets.top + if layout.touch { 110.0 } else { 86.0 }]
		} else if layout.compact {
			let insets = layout.viewport.insets;
			[10.0 + insets.left, insets.top + if layout.touch { 58.0 } else { 42.0 }]
		} else {
			[10.0 * layout.s, 76.0 * layout.s]
		};
		egui::Area::new(egui::Id::unique("host_takeover"))
		. order(egui::Order::Middle)
		. anchor(Align2::LEFT_TOP, offset)
		. show(ctx, |ui| {
			for (seat, info) in &offline {
				ui.horizontal_wrapped(|ui| {
					ui.label(RichText::new(format!(
						"{} is offline",
						info.name,
					)).size(font).color(c32(DANGER)));
					if ui.add(ui::button("Let a bot play for them", font, layout.viewport)).clicked() {
						handle.replace_with_bot(*seat as u8);
					}
				});
			}
		});
	}
	// ---- windows -----------------------------------------------------------------

	fn leave_confirm_window(&mut self, ctx: &Context, viewport: Viewport, motion: ui::WindowMotion) {
		let [w, _] = viewport.content_size();
		let font = (w / 78.0).clamp(12.0, 15.0).max(if viewport.touch { 13.0 } else { 11.0 });
		let small = (font * 0.85).max(if viewport.touch { 11.5 } else { 10.0 });
		let button_height = viewport.button_height(font);
		let inner_width = viewport.fit_width(420.0, 14.0);
		let button_width = ((inner_width - 8.0) * 0.5).max(80.0);
		let mut stay = false;
		let mut leave = false;
		ui::animated_modal_window(
			ctx,
			viewport,
			egui::Id::unique("leave_confirm_modal"),
			"Leave table?",
			420.0,
			button_height,
			motion,
			|ui, body_h| {
			ui::scroll_body(ui, body_h, |ui| {
				ui
				. add(
					egui::Label::new(
						RichText::new("Leave this table and return to the main menu?")
						. size(font)
						. color(c32(CREAM)),
					)
					. wrap(),
				);
				ui.add_space(4.0);
				ui
				. add(
					egui::Label::new(
						RichText::new(
							"An online table closes for you; if you are the host, the whole table shuts down.",
						)
						. size(small)
						. color(c32(TEXT_DIM)),
					)
					. wrap(),
				);
			});
			},
			|ui| {
			ui.horizontal(|ui| {
				ui.spacing_mut().item_spacing.x = 8.0;
				if (
					ui
					. add(
						egui::Button::new(RichText::new("Stay").size(font))
						. min_size(egui::vec2(button_width, button_height)),
					)
					. clicked()
				) {
					stay = true;
				}
				if (
					ui
					. add(
						egui::Button::new(RichText::new("Leave table").size(font).strong())
						. min_size(egui::vec2(button_width, button_height)),
					)
					. clicked()
				) {
					leave = true;
				}
			});
			},
		);
		if stay {
			self.close_overlay(OverlayKind::LeaveConfirm);
		} else if leave {
			self.leave_confirm = false;
			self.leave_requested = true;
		}
	}

	fn token_pick_window(&mut self, ctx: &Context, view: &PlayerView, viewport: Viewport) {
		let _ = view;
		let [w, h] = viewport.content_size();
		let compact = h < 520.0;
		let font = (w / 70.0).clamp(11.0, 16.0) * if compact { 0.95 } else { 1.0 };
		let font = if viewport.touch { font.max(13.0) } else { font };
		let small = (font * 0.85).max(if viewport.touch { 11.5 } else { 9.5 });
		let list_font = if compact {
			(font * 0.9).max(if viewport.touch { 13.0 } else { 9.5 })
		} else {
			font
		};
		let columns = if w < 430.0 { 1 } else { 2 };
		let row_spacing = if compact { 4.0 } else { 5.0 };
		let button_height = viewport.touch_height(if compact { 24.0 } else { (font * 2.2).max(28.0) });
		let selected_count = self.pick_selection.len();
		let mut lock_clicked = false;
		let mut send_tokens: Option<[ShiftToken; 3]> = None;
		{
			let TableScreen { pick_selection, last_token_clicked, .. } = self;
			ui::modal_window(
				ctx,
				viewport,
				"Draft your Shift Tokens",
				470.0,
				button_height,
				|ui, body_h| {
					let description = last_token_clicked.or_else(|| pick_selection.last().copied());
					if let Some(token) = description {
						ui.label(RichText::new(token.name()).size(small).strong().color(c32(GOLD)));
						ui
						. add(
							egui::Label::new(
								RichText::new(token.description()).size(small).color(c32(CREAM)),
							)
							. wrap(),
						);
					} else {
						ui
						. add(
							egui::Label::new(
								RichText::new(
									"Pick 3 different tokens. Hidden from opponents, single use this game. Tap a token to read what it does.",
								)
								. size(small)
								. color(c32(TEXT_DIM)),
							)
							. wrap(),
						);
					}
					ui.add_space(if compact { 3.0 } else { 6.0 });
					let description_height = if description.is_some() {
						small * 3.0
					} else {
						small * 2.4
					};
					let list_height = (body_h - description_height).max(96.0);
					let button_width = (
						(ui.available_width() - 6.0 * (columns as f32 - 1.0)) / columns as f32
					).max(120.0);
					let button_size = egui::vec2(button_width, button_height);
					egui::ScrollArea::vertical()
					. max_height(list_height)
					. auto_shrink([false, true])
					. show(ui, |ui| {
						egui::Grid::new("token_pick_grid")
						. num_columns(columns)
						. spacing([6.0, row_spacing])
						. show(ui, |ui| {
							for (index, token) in ShiftToken::ALL.iter().enumerate() {
								let selected = pick_selection.contains(token);
								let label = if selected {
									format!("[x] {}", token.name())
								} else {
									format!("[  ] {}", token.name())
								};
								let text = (
									RichText::new(label)
									. size(list_font)
									. color(if selected { c32(GOLD) } else { c32(CREAM) })
								);
								if ui.add_sized(button_size, egui::Button::new(text)).clicked() {
									*last_token_clicked = Some(*token);
									if selected {
										pick_selection.retain(|chosen| chosen != token);
									} else if pick_selection.len() < 3 {
										pick_selection.push(*token);
									} else {
										pick_selection.remove(0);
										pick_selection.push(*token);
									}
								}
								if (index + 1) % columns == 0 {
									ui.end_row();
								}
							}
						});
					});
				},
				|ui| {
					let width = viewport.fit_width(if compact { 230.0 } else { 260.0 }, 32.0);
					let ready = selected_count == 3;
					let label = format!("Lock in ({selected_count}/3)");
					if (
						ui
						. add_enabled(
							ready,
							egui::Button::new(RichText::new(label).size(font).strong())
							. min_size(egui::vec2(width, button_height)),
						)
						. clicked()
					) {
						lock_clicked = true;
					}
				},
			);
			if lock_clicked && pick_selection.len() == 3 {
				send_tokens = Some([pick_selection[0], pick_selection[1], pick_selection[2]]);
			}
		}
		if let Some(tokens) = send_tokens {
			self.session.send(Action::PickTokens { tokens });
		}
	}

	fn prime_window(&mut self, ctx: &Context, view: &PlayerView, viewport: Viewport) {
		let dice = match &view.phase {
			ViewPhase::TokenRoll { dice, .. } => *dice,
			_ => return,
		};
		let [w, _] = viewport.content_size();
		let font = if viewport.touch { (w / 70.0).clamp(12.0, 16.0) } else { (w / 70.0).clamp(11.0, 16.0) };
		let small = (font * 0.9).max(if viewport.touch { 11.5 } else { 10.0 });
		let button_height = viewport.button_height(font);
		let inner_width = viewport.fit_width(470.0, 14.0);
		let columns = ui::footer_columns(dice.len(), 190.0, inner_width, 8.0);
		let rows = dice.len().div_ceil(columns);
		let footer_height = rows as f32 * button_height + (rows.saturating_sub(1)) as f32 * 6.0;
		let button_width = if columns == 1 {
			inner_width.min(260.0)
		} else {
			((inner_width - 8.0 * (columns as f32 - 1.0)) / columns as f32).clamp(120.0, 210.0)
		};
		let mut chosen: Option<u8> = None;
		ui::modal_window(ctx, viewport, "Prime Sabacc", 470.0, footer_height, |ui, _| {
			ui
			. add(
				egui::Label::new(
					RichText::new(
						"Choose the pair that becomes the best Sabacc until the next reveal (below Pure Sabacc):",
					)
					. size(small)
					. color(c32(CREAM)),
				)
				. wrap(),
			);
		}, |ui| {
			ui.horizontal_wrapped(|ui| {
				for (index, value) in dice.iter().enumerate() {
					if (
						ui
						. add(
							egui::Button::new(
								RichText::new(format!("Make {value}/{value} Prime")).size(font).strong(),
							)
							. min_size(egui::vec2(button_width, button_height)),
						)
						. clicked()
					) {
						chosen = Some(index as u8);
					}
				}
			});
		});
		if let Some(die) = chosen {
			self.session.send(Action::ChooseDie { die });
		}
	}

	fn reveal_window(&mut self, ctx: &Context, view: &PlayerView, seats: &[SeatDisplay], viewport: Viewport) {
		let _ = seats;
		let offer = match (&view.phase, view.dice_offer) {
			(ViewPhase::Reveal, Some(offer)) => offer,
			_ => return,
		};
		if offer.player != view.you {
			return;
		}
		let [w, _] = viewport.content_size();
		let font = if viewport.touch { (w / 70.0).clamp(12.0, 16.0) } else { (w / 70.0).clamp(11.0, 16.0) };
		let small = (font * 0.9).max(if viewport.touch { 11.5 } else { 10.0 });
		let button_height = viewport.button_height(font);
		let inner_width = viewport.fit_width(470.0, 14.0);
		let columns = ui::footer_columns(offer.dice.len(), 130.0, inner_width, 8.0);
		let rows = offer.dice.len().div_ceil(columns);
		let footer_height = rows as f32 * button_height + (rows.saturating_sub(1)) as f32 * 6.0;
		let button_width = if columns == 1 {
			inner_width.min(220.0)
		} else {
			((inner_width - 8.0 * (columns as f32 - 1.0)) / columns as f32).clamp(96.0, 140.0)
		};
		let own = view.your_hand.map(|hand| hand[offer.family.index()]);
		let card_label = own.map(|card| card_name(&card)).unwrap_or_else(|| "Imposter".to_string());
		let mut chosen: Option<u8> = None;
		ui::modal_window(ctx, viewport, "Imposter roll", 470.0, footer_height, |ui, _| {
			ui
			. add(
				egui::Label::new(
					RichText::new(format!(
						"Your {card_label} takes one of the rolled values. Pick one:",
					))
					. size(small)
					. color(c32(CREAM)),
				)
				. wrap(),
			);
		}, |ui| {
			ui.horizontal_wrapped(|ui| {
				for (index, value) in offer.dice.iter().enumerate() {
					if (
						ui
						. add(
							egui::Button::new(RichText::new(format!("Take {value}")).size(font).strong())
							. min_size(egui::vec2(button_width, button_height)),
						)
						. clicked()
					) {
						chosen = Some(index as u8);
					}
				}
			});
		});
		if let Some(die) = chosen {
			self.session.send(Action::ChooseDie { die });
		}
	}

	fn summary_window(
		&mut self,
		ctx: &Context,
		view: &PlayerView,
		seats: &[SeatDisplay],
		viewport: Viewport,
	) {
		let [w, _] = viewport.content_size();
		let font = if viewport.touch { (w / 78.0).clamp(12.0, 15.0) } else { (w / 78.0).clamp(11.0, 15.0) };
		let small = (font * 0.85).max(if viewport.touch { 11.5 } else { 10.0 });
		let Some(summary) = view.last_round.as_ref() else {
			return;
		};
		let game_over = view.phase == ViewPhase::GameOver;
		let title = if game_over {
			"Game over".to_string()
		} else {
			format!("Round {} complete", summary.round)
		};
		let footer_height = viewport.button_height(font);
		let can_continue = view.can_continue();
		let host = seats.first().map(|info| info.name.clone()).unwrap_or_else(|| "the host".to_string());
		let mut continue_clicked = false;
		let mut back_clicked = false;
		ui::modal_window(ctx, viewport, title, 580.0, footer_height, |ui, body_h| {
			ui::scroll_body(ui, body_h, |ui| {
				summary_table(ui, summary, seats, view.you, font, small);
				ui.add_space(8.0);
				let effects = summary_effects_text(summary);
				if !effects.is_empty() {
					ui
					. add(
						egui::Label::new(RichText::new(effects).size(small).color(c32(TEXT_DIM)))
						. wrap(),
					);
				}
				if game_over {
					if let Some(outcome) = view.outcome.as_ref() {
						let names: Vec<String> = (
							outcome
							. winners
							. iter()
							. map(|id| seat_label_full(view, seats, *id))
							. collect()
						);
						let verb = winner_verb(view, &outcome.winners);
						let text = format!("{} {} the game!", names.join(" and "), verb);
						ui.add_space(6.0);
						ui
						. add(
							egui::Label::new(RichText::new(text).size(font).strong().color(c32(GOLD)))
							. wrap(),
						);
					}
				}
			});
		}, |ui| {
			if game_over {
				if (
					ui
					. add(
						egui::Button::new(RichText::new("Back to main menu").size(font))
						. min_size(egui::vec2(viewport.fit_width(260.0, 32.0), footer_height)),
					)
					. clicked()
				) {
					back_clicked = true;
				}
			} else if can_continue {
				if (
					ui
					. add(
						egui::Button::new(RichText::new("Next round").size(font).strong())
						. min_size(egui::vec2(viewport.fit_width(260.0, 32.0), footer_height)),
					)
					. clicked()
				) {
					continue_clicked = true;
				}
			} else {
				ui
				. add(
					egui::Label::new(
						RichText::new(format!("Waiting for {host} to start the next round..."))
						. size(small)
						. color(c32(TEXT_DIM)),
					)
					. wrap(),
				);
			}
		});
		if back_clicked {
			self.leave_requested = true;
		} else if continue_clicked {
			self.session.send(Action::Continue);
		}
	}

	fn token_panel_window(
		&mut self,
		ctx: &Context,
		layout: &Layout,
		view: &PlayerView,
		seats: &[SeatDisplay],
		viewport: Viewport,
		motion: ui::WindowMotion,
	) {
		if !self.token_panel {
			return;
		}
		let font = layout.font(14.0).max(if viewport.touch { 13.0 } else { 10.5 });
		let small = layout.font(11.5).max(if viewport.touch { 11.5 } else { 9.5 });
		let footer_height = viewport.button_height(font);
		let connected = self.session.is_connected();
		let mut close = false;
		let mut chosen: Option<Action> = None;
		let sheet_width = if viewport.touch { 520.0 } else { 360.0 };
		ui::animated_sheet_window(
			ctx,
			viewport,
			egui::Id::unique("shift_tokens_sheet"),
			"Shift Tokens",
			sheet_width,
			footer_height,
			motion,
			|ui, body_h| {
			ui::scroll_body(ui, body_h, |ui| {
				if view.your_tokens.is_empty() {
					ui
					. add(
						egui::Label::new(
							RichText::new("You have no shift tokens left this game.")
							. size(font)
							. color(c32(TEXT_DIM)),
						)
						. wrap(),
					);
				}
				for token in &view.your_tokens {
					ui.add_space(4.0);
					ui.label(RichText::new(format!(
						"{}  ({})",
						token.name(),
						token.kind().name(),
					)).size(font).strong().color(c32(GOLD)));
					ui
					. add(
						egui::Label::new(RichText::new(token.description()).size(small).color(c32(CREAM)))
						. wrap(),
					);
					let actions: Vec<Action> = (
						view
						. legal
						. iter()
						. filter(|action| matches!(
							action,
							Action::PlayToken { token: played, .. } if played == token,
						))
						. cloned()
						. collect()
					);
					if actions.is_empty() {
						let reason = if !connected {
							"unavailable while offline"
						} else if view.phase == ViewPhase::Turn && view.active == Some(view.you) {
							if view.turn_token_played {
								"already played a token this turn"
							} else if token.requires_target() {
								"no legal target right now"
							} else {
								"not available right now"
							}
						} else {
							"only on your turn"
						};
						ui.label(RichText::new(format!("({reason})")).size(small).color(c32(TEXT_DIM)));
					} else {
						ui.horizontal_wrapped(|ui| {
							for action in actions {
								if let Action::PlayToken { target, .. } = &action {
									let label = match target {
										None => "Play".to_string(),
										Some(target) if *target == view.you => {
											"Play on yourself".to_string()
										}
										Some(target) => format!("Play on {}", seat_label_full(
											view,
											seats,
											*target,
										)),
									};
									if ui.add(ui::button(label, font, viewport)).clicked() {
										chosen = Some(action.clone());
									}
								}
							}
						});
					}
				}
			});
			},
			|ui| {
			if ui.add(ui::button("Close", font, viewport)).clicked() {
				close = true;
			}
			},
		);
		if let Some(action) = chosen {
			self.session.send(action);
			self.finish_overlay_close(OverlayKind::TokenPanel);
		} else if close {
			self.close_overlay(OverlayKind::TokenPanel);
		}
	}

	fn rules_window(&mut self, ctx: &Context, layout: &Layout, viewport: Viewport, motion: ui::WindowMotion) {
		if !self.show_rules {
			return;
		}
		let font = layout.font(13.0).max(if viewport.touch { 12.5 } else { 10.5 });
		let small = layout.font(11.5).max(if viewport.touch { 11.5 } else { 9.5 });
		let footer_height = viewport.button_height(font);
		let mut close = false;
		ui::animated_modal_window(
			ctx,
			viewport,
			egui::Id::unique("rules_modal"),
			"Kessel Sabacc rules",
			560.0,
			footer_height,
			motion,
			|ui, body_h| {
			ui::scroll_body(ui, body_h, |ui| {
				for line in RULES_LINES {
					ui
					. add(
						egui::Label::new(RichText::new(*line).size(small).color(c32(CREAM)))
						. wrap(),
					);
					ui.add_space(3.0);
				}
			});
			},
			|ui| {
			if ui.add(ui::button("Close", font, viewport)).clicked() {
				close = true;
			}
			},
		);
		if close {
			self.close_overlay(OverlayKind::Rules);
		}
	}
}

const RULES_LINES: &[&str] = &[
	"Goal: finish the round with the strongest two-card hand (one Sand, one Blood). The last player with chips wins the game.",
	"Pairs (Sabacc) beat non-pairs. Among pairs, lower is better: Pure Sabacc (two Sylops, 0/0) is best, then 1/1, 2/2 ... 6/6.",
	"Non-pairs are ranked by the difference between their two cards; equal difference goes to the lower cards (1/3 beats 2/4). Equal hands tie and both winners get their investments back.",
	"Each round every player takes 3 turns. On a turn: optionally play one shift token, then Draw or Stand.",
	"Draw (1 chip, paid into your hand pot): take the top card of either face-down deck or either face-up discard pile, then discard either that card or the matching-family card in your hand. You always hold one Sand and one Blood.",
	"Stand: do nothing. You are 'in Stand' until you next draw this round.",
	"Reveal: hands flip. Each Imposter rolls two dice and its owner picks one value. Winners recover their hand pot; losers lose theirs and pay a tax (1 for a losing pair, the difference for a non-pair).",
	"Any player with 0 chips after the reveal is out. The last player with chips wins.",
	"Markdown: Sylops count as 0 - Sylop + number is not a pair (tax = number); Pure stays 0/0 and best. Cook the Books: pair order inverts (6/6 best, Pure worst). Major Fraud: Imposters count as 6, no dice. Prime Sabacc: your chosen pair becomes best, below Pure.",
	"Immunity blocks opponents' Stock/Tax/Trick tokens (tariffs, audits, Embargo, Embezzlement, Exhaustion, Direct Transaction) but not Fix tokens. Embargo forces the next player to Stand once.",
];

// ---- layout helpers ---------------------------------------------------------------

#[derive(Clone, Copy)]
struct BaseRect {
	center: [f32; 2],
	half: [f32; 2],
}

struct OppSlot {
	player: PlayerId,
	center: [f32; 2],
	half: [f32; 2],
}

struct PileSlot {
	center: [f32; 2],
	half: [f32; 2],
}

struct Layout {
	s: f32,
	ox: f32,
	oy: f32,
	w: f32,
	h: f32,
	viewport: Viewport,
	compact: bool,
	touch: bool,
	portrait: bool,
	center_x: f32,
	banner_center: [f32; 2],
	ring_center: [f32; 2],
	dice_center: [f32; 2],
	pick_prompt_center: [f32; 2],
	you: PlayerId,
	opponents: Vec<OppSlot>,
	piles: [PileSlot; 4],
	my_panel_center: [f32; 2],
	my_panel_half: [f32; 2],
	own_chips_center: [f32; 2],
	own_tokens_center: [f32; 2],
	my_hand_centers: [[f32; 2]; 2],
	hand_card_size_base: [f32; 2],
	hand_outside_offset: f32,
	opponent_card_size_base: [f32; 2],
	opponent_inside_offset: f32,
	opponent_outside_offset: f32,
	opponent_card_y_offset: f32,
}

impl Layout {
	fn new(view: &PlayerView, viewport: Viewport) -> Layout {
		let screen = viewport.content_size();
		let portrait = screen[1] > screen[0] * 1.08;
		let seat_count = view.players.len();
		let opponents_order: Vec<PlayerId> = (
			(1..seat_count)
			. map(|offset| (usize::from(view.you) + offset) as PlayerId % seat_count as PlayerId)
			. collect()
		);
		if portrait {
			return Layout::portrait(view, viewport, opponents_order);
		}
		let s = (screen[0] / BASE_W).min(screen[1] / BASE_H);
		let ox = viewport.insets.left + (screen[0] - BASE_W * s) * 0.5;
		let oy = viewport.insets.top + (screen[1] - BASE_H * s) * 0.5;
		let count = opponents_order.len();
		let mut opponents = Vec::with_capacity(count);
		for (index, player) in opponents_order.into_iter().enumerate() {
			let x = match count {
				1 => 500.0,
				2 => 270.0 + index as f32 * 460.0,
				_ => 170.0 + index as f32 * 330.0,
			};
			opponents.push(OppSlot {
				player,
				center: [x, OPPONENT_PANEL_Y],
				half: OPPONENT_PANEL_HALF,
			});
		}
		let pile_center = |x: f32| PileSlot { center: [x, 312.0], half: [35.0, 49.0] };
		let piles = [pile_center(316.0), pile_center(424.0), pile_center(576.0), pile_center(684.0)];
		let compact = viewport.touch || screen[0] < 900.0 || screen[1] < 560.0;
		Layout {
			s,
			ox,
			oy,
			w: viewport.size[0],
			h: viewport.size[1],
			viewport,
			compact,
			touch: viewport.touch,
			portrait: false,
			center_x: 500.0,
			banner_center: [500.0, BANNER_BASE_Y],
			ring_center: [500.0, 316.0],
			dice_center: [500.0, 316.0],
			pick_prompt_center: [500.0, 520.0],
			you: view.you,
			opponents,
			piles,
			my_panel_center: MY_PANEL_CENTER,
			my_panel_half: MY_PANEL_HALF,
			own_chips_center: [0.0, 0.0],
			own_tokens_center: [0.0, 0.0],
			my_hand_centers: [[436.0, 520.0], [564.0, 520.0]],
			hand_card_size_base: HAND_CARD_BASE_SIZE,
			hand_outside_offset: HAND_OUTSIDE_OFFSET,
			opponent_card_size_base: OPPONENT_CARD_BASE_SIZE,
			opponent_inside_offset: OPPONENT_CARD_INSIDE_OFFSET,
			opponent_outside_offset: OPPONENT_CARD_OUTSIDE_OFFSET,
			opponent_card_y_offset: OPPONENT_CARD_Y_OFFSET,
		}
	}

	fn portrait(view: &PlayerView, viewport: Viewport, opponents_order: Vec<PlayerId>) -> Layout {
		let content = viewport.content_size();
		let base_w = 420.0;
		let s = content[0] / base_w;
		let base_h = content[1] / s;
		let touch = viewport.touch;
		let top_reserved = if touch { 108.0 } else { 80.0 } / s;
		let bottom_reserved = if touch { 124.0 } else { 112.0 } / s;
		let button_height = if touch { 48.0 } else { 36.0 };
		let hint_height = if touch { 17.0 } else { 15.0 };
		let hud_height = if touch { PORTRAIT_HUD_HEIGHT_TOUCH } else { PORTRAIT_HUD_HEIGHT_DESKTOP };
		let action_row_top = 8.0 + button_height + 4.0 + hint_height + 4.0 + hud_height;
		let hud_tile_offset = if touch { 24.0 } else { 20.0 };
		let hud_y = base_h - (action_row_top - hud_tile_offset) / s;
		let center_x = base_w * 0.5;
		let hand_size = [96.0, 140.0];
		let hand_y = base_h - bottom_reserved - hand_size[1] * 0.5 - 4.0;
		let hand_centers = [
			[center_x - 52.0, hand_y],
			[center_x + 52.0, hand_y],
		];
		let hand_top = hand_y - hand_size[1] * 0.5;
		let pile_half = [27.0, 37.0];
		let pile_y = hand_top - 72.0;
		let gap = 54.0;
		let left = (base_w - (4.0 * pile_half[0] * 2.0 + 3.0 * gap)) * 0.5;
		let pile_center = |index: usize| PileSlot {
			center: [
				left + pile_half[0] + index as f32 * (pile_half[0] * 2.0 + gap),
				pile_y,
			],
			half: pile_half,
		};
		let piles = [pile_center(0), pile_center(1), pile_center(2), pile_center(3)];
		let count = opponents_order.len().max(1);
		let panel_width = match count {
			1 => 240.0,
			2 => 190.0,
			_ => 128.0,
		};
		let panel_half = [panel_width * 0.5, 78.0];
		let panel_gap = 8.0;
		let total = count as f32 * panel_width + (count as f32 - 1.0) * panel_gap;
		let start = (base_w - total) * 0.5;
		let panel_y = top_reserved + 4.0 + panel_half[1];
		let mut opponents = Vec::with_capacity(opponents_order.len());
		for (index, player) in opponents_order.into_iter().enumerate() {
			opponents.push(OppSlot {
				player,
				center: [
					start + panel_half[0] + index as f32 * (panel_width + panel_gap),
					panel_y,
				],
				half: panel_half,
			});
		}
		let opponent_bottom = panel_y + panel_half[1];
		let pile_top = pile_y - pile_half[1];
		let banner_y = ((opponent_bottom + pile_top) * 0.5).clamp(opponent_bottom + 18.0, pile_top - 24.0);
		let compact = true;
		Layout {
			s,
			ox: viewport.insets.left,
			oy: viewport.insets.top,
			w: viewport.size[0],
			h: viewport.size[1],
			viewport,
			compact,
			touch,
			portrait: true,
			center_x,
			banner_center: [center_x, banner_y],
			ring_center: [center_x, pile_y],
			dice_center: [center_x, banner_y + 68.0],
			pick_prompt_center: [center_x, hand_y],
			you: view.you,
			opponents,
			piles,
			my_panel_center: [center_x, hand_y],
			my_panel_half: [70.0, 45.0],
			own_chips_center: [66.0, hud_y],
			own_tokens_center: [371.0, hud_y],
			my_hand_centers: hand_centers,
			hand_card_size_base: hand_size,
			hand_outside_offset: 104.0,
			opponent_card_size_base: [28.0, 40.0],
			opponent_inside_offset: 16.0,
			opponent_outside_offset: 42.0,
			opponent_card_y_offset: 32.0,
		}
	}

	fn hand_base_center(&self, family: Family) -> [f32; 2] {
		self.my_hand_centers[family.index()]
	}

	fn outside_hand_base_center(&self, family: Family) -> [f32; 2] {
		let base = self.hand_base_center(family);
		let offset = match family {
			Family::Sand => -self.hand_outside_offset,
			Family::Blood => self.hand_outside_offset,
		};
		[base[0] + offset, base[1]]
	}

	fn hand_center(&self, family: Family) -> [f32; 2] {
		self.map(self.hand_base_center(family))
	}

	fn outside_hand_center(&self, family: Family) -> [f32; 2] {
		self.map(self.outside_hand_base_center(family))
	}

	fn hand_card_size(&self) -> [f32; 2] {
		[self.sc(self.hand_card_size_base[0]), self.sc(self.hand_card_size_base[1])]
	}

	fn hand_hit(&self, base_center: [f32; 2], pos: [f32; 2]) -> bool {
		let rect = BaseRect { center: base_center, half: HAND_HIT_HALF };
		self.hit(rect, pos)
	}

	/// Portrait compact chip tile centres in base coordinates, plus the chip stack radius.
	fn portrait_chip_tiles(&self, seat: PlayerId) -> Option<([f32; 2], [f32; 2], f32)> {
		if !self.portrait {
			return None;
		}
		if seat == self.you {
			let step = PORTRAIT_OWN_CHIP_TILE_SIZE[0] + PORTRAIT_OWN_CHIP_GAP;
			let radius = PORTRAIT_OWN_CHIP_TILE_SIZE[1] * 0.19;
			Some((
				[self.own_chips_center[0] - step * 0.5, self.own_chips_center[1]],
				[self.own_chips_center[0] + step * 0.5, self.own_chips_center[1]],
				radius,
			))
		} else {
			let slot = self.opponents.iter().find(|slot| slot.player == seat)?;
			let step = PORTRAIT_OPPONENT_CHIP_TILE_SIZE[0] + PORTRAIT_OPPONENT_CHIP_GAP;
			let radius = PORTRAIT_OPPONENT_CHIP_TILE_SIZE[1] * 0.19;
			let group = [slot.center[0], slot.center[1] + PORTRAIT_OPPONENT_CHIPS_Y_OFFSET];
			Some((
				[group[0] - step * 0.5, group[1]],
				[group[0] + step * 0.5, group[1]],
				radius,
			))
		}
	}

	fn slot_rect(&self, slot: CardSlot) -> Option<([f32; 2], [f32; 2])> {
		match slot {
			CardSlot::Pile(source) => {
				let pile = &self.piles[pile_index_for(source)];
				Some((
					self.map(pile.center),
					[self.sc(pile.half[0] * 2.0), self.sc(pile.half[1] * 2.0)],
				))
			}
			CardSlot::HandInside(family) => Some((self.hand_center(family), self.hand_card_size())),
			CardSlot::HandOutside(family) => {
				Some((self.outside_hand_center(family), self.hand_card_size()))
			}
			CardSlot::OpponentInside { seat, family } => {
				let slot = self.opponents.iter().find(|slot| slot.player == seat)?;
				Some((
					opponent_card_center(self, slot.center, family, false),
					opponent_card_size(self),
				))
			}
			CardSlot::OpponentOutside { seat, family } => {
				let slot = self.opponents.iter().find(|slot| slot.player == seat)?;
				Some((
					opponent_card_center(self, slot.center, family, true),
					opponent_card_size(self),
				))
			}
		}
	}

	fn map(&self, base: [f32; 2]) -> [f32; 2] {
		[self.ox + base[0] * self.s, self.oy + base[1] * self.s]
	}

	fn sc(&self, value: f32) -> f32 {
		value * self.s
	}

	fn font(&self, base_px: f32) -> f32 {
		let minimum = if self.touch { 10.5 } else { 9.5 };
		(base_px * self.s * 1.18).max(minimum)
	}

	fn action_width(&self) -> f32 {
		if self.compact {
			(self.viewport.content_size()[0] * 0.20).clamp(132.0, 180.0)
		} else {
			214.0 * self.s
		}
	}

	fn action_button_height(&self) -> f32 {
		if self.touch {
			44.0
		} else if self.compact {
			32.0
		} else {
			(36.0 * self.s).max(26.0)
		}
	}

	fn top_button_height(&self) -> f32 {
		if self.touch {
			44.0
		} else {
			0.0
		}
	}

	fn pile_names(&self) -> [&'static str; 4] {
		if self.portrait {
			["S. DISCARD", "S. DECK", "B. DECK", "B. DISCARD"]
		} else {
			["SAND DISCARD", "SAND DECK", "BLOOD DECK", "BLOOD DISCARD"]
		}
	}

	fn hit(&self, rect: BaseRect, pos: [f32; 2]) -> bool {
		let center = self.map(rect.center);
		(pos[0] - center[0]).abs() <= rect.half[0] * self.s
		&& (pos[1] - center[1]).abs() <= rect.half[1] * self.s
	}

	fn pile_hit(&self, slot: &PileSlot, pos: [f32; 2]) -> bool {
		// Ensure the effective hit box is at least a 44 dp touch target around the slot.
		let min_half = if self.touch { 22.0 / self.s } else { 0.0 };
		let half_x = (slot.half[0] + 8.0).max(min_half);
		let half_y = (slot.half[1] + 10.0).max(min_half);
		let rect = BaseRect { center: slot.center, half: [half_x, half_y] };
		self.hit(rect, pos)
	}
}

fn draw_panel_tile(shapes: &mut Vec<Shape>, center: [f32; 2], size: [f32; 2], radius: f32) {
	shapes.push(Shape::rect(
		center,
		[size[0] + 2.0, size[1] + 2.0],
		radius + 1.0,
		GOLD_DIM.with_alpha(0.40),
	));
	shapes.push(Shape::rect(center, size, radius, Color::rgba(0.15, 0.16, 0.20, 0.88)));
}

fn draw_panel_shell(
	shapes: &mut Vec<Shape>,
	layout: &Layout,
	metrics: PanelMetrics,
	active: f32,
	outline_strength: f32,
	pulse: f32,
	dimmed: bool,
) {
	let center = layout.map(metrics.center);
	let half = [layout.sc(metrics.half[0]), layout.sc(metrics.half[1])];
	let size = [half[0] * 2.0, half[1] * 2.0];
	outline::draw_rounded(shapes, center, size, layout.sc(16.0), outline_strength, pulse, layout.s);
	let base_alpha = if dimmed { 0.45 } else { 0.92 };
	shapes.push(Shape::rect(center, size, layout.sc(16.0), PANEL.with_alpha(base_alpha)));
	if active > 0.001 {
		shapes.push(Shape::rect(center, [
			size[0] - layout.sc(4.0),
			size[1] - layout.sc(4.0),
		], layout.sc(14.0), PANEL.with_alpha(0.95 * active)));
	}
}

fn draw_chip_column(
	shapes: &mut Vec<Shape>,
	texts: &mut Vec<SceneText>,
	layout: &Layout,
	metrics: PanelMetrics,
	chips: u8,
	hand_pot: u8,
) {
	let label_font = layout.font(if metrics.compact { 9.0 } else { 10.5 });
	let tile_size_base = metrics.chip_tile_size();
	let tile_size = [layout.sc(tile_size_base[0]), layout.sc(tile_size_base[1])];
	let rows = [
		(ChipTile::Hand, format!("Hand ({chips})"), chips, GOLD),
		(ChipTile::Pot, format!("Pot ({hand_pot})"), hand_pot, GOLD),
	];
	for (tile, label, count, color) in rows {
		texts.push(SceneText::new(
			layout.map(metrics.chip_label_center(tile)),
			label,
			label_font,
			CREAM,
			Align2::CENTER_CENTER,
		));
		let center = layout.map(metrics.chip_tile_center(tile));
		draw_panel_tile(shapes, center, tile_size, layout.sc(7.0));
		let radius = layout.sc(tile_size_base[1] * 0.19);
		let stack_center = [center[0], center[1] + radius * 1.5];
		draw_chip_stack(shapes, stack_center, count, radius, 1.0, color);
	}
}

fn draw_compact_chip_tiles(
	shapes: &mut Vec<Shape>,
	texts: &mut Vec<SceneText>,
	layout: &Layout,
	centers: ([f32; 2], [f32; 2]),
	tile_size: [f32; 2],
	chips: u8,
	hand_pot: u8,
	label_font_base: f32,
) {
	let entries = [
		(centers.0, format!("Hand {chips}"), chips),
		(centers.1, format!("Pot {hand_pot}"), hand_pot),
	];
	for (base_center, label, count) in entries {
		let label_pos = layout.map([
			base_center[0],
			base_center[1] - tile_size[1] * 0.5 - 7.0,
		]);
		texts.push(SceneText::new(
			label_pos,
			label,
			layout.font(label_font_base),
			CREAM,
			Align2::CENTER_CENTER,
		));
		let screen_center = layout.map(base_center);
		let size = [layout.sc(tile_size[0]), layout.sc(tile_size[1])];
		draw_panel_tile(shapes, screen_center, size, layout.sc(6.0));
		let radius = layout.sc(tile_size[1] * 0.19);
		let stack_center = [screen_center[0], screen_center[1] + radius * 1.5];
		draw_chip_stack(shapes, stack_center, count, radius, 1.0, GOLD);
	}
}

fn own_token_slots(view: &PlayerView) -> [TokenSlot; 3] {
	let mut slots = [TokenSlot::Empty; 3];
	let mut index = 0usize;
	let me = &view.players[usize::from(view.you)];
	for token in &view.your_tokens {
		if index < 3 {
			slots[index] = TokenSlot::Active(*token);
			index += 1;
		}
	}
	for token in &me.played_tokens {
		if index < 3 {
			slots[index] = TokenSlot::Used(*token);
			index += 1;
		}
	}
	slots
}

fn opponent_token_slots(player: &PublicPlayer) -> [TokenSlot; 3] {
	let mut slots = [TokenSlot::Empty; 3];
	for (index, token) in player.played_tokens.iter().take(3).enumerate() {
		slots[index] = TokenSlot::Used(*token);
	}
	let played_count = player.played_tokens.len().min(3);
	let hidden = usize::from(player.tokens_left).min(3usize.saturating_sub(played_count));
	for index in played_count..(played_count + hidden) {
		slots[index] = TokenSlot::Hidden;
	}
	slots
}

fn visible_token_hits(layout: &Layout, view: &PlayerView) -> Vec<TokenHit> {
	let mut hits = Vec::new();
	for seat in std::iter::once(view.you).chain(layout.opponents.iter().map(|slot| slot.player)) {
		let slots = if seat == view.you {
			own_token_slots(view)
		} else {
			opponent_token_slots(&view.players[usize::from(seat)])
		};
		if layout.portrait {
			let (row_center, spacing, radius_base): ([f32; 2], f32, f32) = if seat == view.you {
				(layout.own_tokens_center, 27.0, 11.5)
			} else {
				let Some(slot) = layout.opponents.iter().find(|slot| slot.player == seat) else {
					continue;
				};
				([slot.center[0], slot.center[1] + 46.0], 26.0, 10.5)
			};
			let half_base = (spacing * 0.5).max(radius_base + 2.5);
			for (index, slot) in slots.iter().enumerate() {
				let token = match slot {
					TokenSlot::Active(token) | TokenSlot::Used(token) => *token,
					_ => continue,
				};
				let base = [
					row_center[0] + (index as f32 - 1.0) * spacing,
					row_center[1],
				];
				hits.push(TokenHit {
					seat,
					token,
					center: layout.map(base),
					half: [layout.sc(half_base), layout.sc(half_base)],
				});
			}
		} else {
			let Some(metrics) = PanelMetrics::from_seat(layout, seat) else {
				continue;
			};
			let size = metrics.token_slot_size();
			for (index, slot) in slots.iter().enumerate() {
				let token = match slot {
					TokenSlot::Active(token) | TokenSlot::Used(token) => *token,
					_ => continue,
				};
				hits.push(TokenHit {
					seat,
					token,
					center: layout.map(metrics.token_slot_center(index)),
					half: [
						layout.sc(size[0] * 0.5 + 3.0),
						layout.sc(size[1] * 0.5 + 3.0),
					],
				});
			}
		}
	}
	hits
}

fn token_hit_at(layout: &Layout, view: &PlayerView, pos: [f32; 2]) -> Option<TokenHit> {
	let mut best: Option<(f32, TokenHit)> = None;
	for hit in visible_token_hits(layout, view) {
		let dx = pos[0] - hit.center[0];
		let dy = pos[1] - hit.center[1];
		if dx.abs() <= hit.half[0] && dy.abs() <= hit.half[1] {
			let distance = dx * dx + dy * dy;
			if best.map(|(best_distance, _)| distance < best_distance).unwrap_or(true) {
				best = Some((distance, hit));
			}
		}
	}
	best.map(|(_, hit)| hit)
}

fn toggled_token_tip(
	current: Option<TokenTipTarget>,
	tapped: Option<TokenTipTarget>,
) -> Option<TokenTipTarget> {
	match (current, tapped) {
		(_, None) => None,
		(Some(current), Some(tapped)) if current == tapped => None,
		(_, Some(tapped)) => Some(tapped),
	}
}

fn draw_compact_token_row(
	shapes: &mut Vec<Shape>,
	texts: &mut Vec<SceneText>,
	layout: &Layout,
	center: [f32; 2],
	slots: [TokenSlot; 3],
	spacing: f32,
	radius_base: f32,
	font_base: f32,
) {
	let radius = layout.sc(radius_base);
	let font = layout.font(font_base).max(6.0);
	for (index, slot) in slots.iter().enumerate() {
		if matches!(slot, TokenSlot::Empty) {
			continue;
		}
		let pos = layout.map([
			center[0] + (index as f32 - 1.0) * spacing,
			center[1],
		]);
		match slot {
			TokenSlot::Empty => {}
			TokenSlot::Hidden => draw_token_back(shapes, texts, layout, pos, radius),
			TokenSlot::Active(token) => {
				draw_token_badge(shapes, texts, pos, radius, *token, 1.0, font);
			}
			TokenSlot::Used(token) => {
				draw_token_badge_dimmed(shapes, texts, pos, radius, *token, 1.0, font);
			}
		}
	}
}

fn draw_token_back(
	shapes: &mut Vec<Shape>,
	texts: &mut Vec<SceneText>,
	layout: &Layout,
	center: [f32; 2],
	radius: f32,
) {
	shapes.push(Shape::circle(center, radius, GOLD_DIM.with_alpha(0.85)));
	shapes.push(Shape::circle(center, radius * 0.82, Color::rgb(0.10, 0.08, 0.07)));
	texts.push(SceneText::new(
		center,
		"?",
		layout.font(9.0).max(7.0),
		TEXT_DIM,
		Align2::CENTER_CENTER,
	));
}

fn draw_token_column(
	shapes: &mut Vec<Shape>,
	texts: &mut Vec<SceneText>,
	layout: &Layout,
	metrics: PanelMetrics,
	slots: [TokenSlot; 3],
) {
	let slot_size_base = metrics.token_slot_size();
	let slot_size = [layout.sc(slot_size_base[0]), layout.sc(slot_size_base[1])];
	let name_font = layout.font(8.6);
	let badge_radius = if metrics.compact { layout.sc(11.0) } else { layout.sc(10.5) };
	let badge_font = layout.font(if metrics.compact { 8.0 } else { 8.5 }).max(6.5);
	for (index, slot) in slots.iter().enumerate() {
		let center = layout.map(metrics.token_slot_center(index));
		draw_panel_tile(shapes, center, slot_size, layout.sc(7.0));
		let badge_center = if metrics.compact {
			center
		} else {
			[center[0] - slot_size[0] * 0.5 + layout.sc(17.0), center[1]]
		};
		match slot {
			TokenSlot::Empty => {}
			TokenSlot::Hidden => draw_token_back(shapes, texts, layout, badge_center, badge_radius),
			TokenSlot::Active(token) => {
				draw_token_badge(
					shapes,
					texts,
					badge_center,
					badge_radius,
					*token,
					1.0,
					badge_font,
				);
				if !metrics.compact {
					texts.push(SceneText::new(
						[center[0] - slot_size[0] * 0.5 + layout.sc(32.0), center[1]],
						token.name(),
						name_font,
						CREAM,
						Align2::LEFT_CENTER,
					));
				}
			}
			TokenSlot::Used(token) => {
				draw_token_badge_dimmed(
					shapes,
					texts,
					badge_center,
					badge_radius,
					*token,
					1.0,
					badge_font,
				);
				if !metrics.compact {
					texts.push(SceneText::new(
						[center[0] - slot_size[0] * 0.5 + layout.sc(32.0), center[1]],
						token.name(),
						name_font,
						TEXT_DIM,
						Align2::LEFT_CENTER,
					));
				}
			}
		}
	}
}

fn animated_chip_counts(chips: u8, hand_pot: u8, animating: bool) -> (u8, u8) {
	if animating {
		(chips.saturating_add(1), hand_pot.saturating_sub(1))
	} else {
		(chips, hand_pot)
	}
}

fn draw_chip_flight(shapes: &mut Vec<Shape>, layout: &Layout, now: Instant, flight: &ChipFlight) {
	let progress = flight_progress_duration(flight.started, now, CHIP_FLIGHT_SECONDS);
	if progress >= 1.0 {
		return;
	}
	let (from_base, to_base, radius_base, arc_base) = if layout.portrait {
		let Some((hand, pot, radius)) = layout.portrait_chip_tiles(flight.seat) else {
			return;
		};
		(hand, pot, radius, 6.0)
	} else {
		let Some(metrics) = PanelMetrics::from_seat(layout, flight.seat) else {
			return;
		};
		(
			metrics.chip_tile_center(ChipTile::Hand),
			metrics.chip_tile_center(ChipTile::Pot),
			7.5,
			12.0,
		)
	};
	let from = layout.map(from_base);
	let to = layout.map(to_base);
	let eased = outline::smoothstep(progress);
	let center = [
		from[0] + (to[0] - from[0]) * eased,
		from[1] + (to[1] - from[1]) * eased - layout.sc(arc_base) * (PI * eased).sin(),
	];
	draw_chip_stack(shapes, center, 1, layout.sc(radius_base), 1.0, GOLD);
}

fn token_fx_destinations(event: &TokenPlayEvent) -> Vec<TokenFxAnchor> {
	match event.token {
		ShiftToken::FreeDraw
		| ShiftToken::Refund
		| ShiftToken::ExtraRefund
		| ShiftToken::Immunity => vec![TokenFxAnchor::Player(event.actor)],
		ShiftToken::TargetTariff
		| ShiftToken::TargetAudit
		| ShiftToken::Exhaustion
		| ShiftToken::DirectTransaction
		| ShiftToken::Embargo => (
			event
			. target
			. map(TokenFxAnchor::Player)
			. into_iter()
			. collect()
		),
		ShiftToken::GeneralTariff
		| ShiftToken::GeneralAudit
		| ShiftToken::Embezzlement => (
			event
			. affected
			. iter()
			. copied()
			. map(TokenFxAnchor::Player)
			. collect()
		),
		ShiftToken::Markdown
		| ShiftToken::CookTheBooks
		| ShiftToken::MajorFraud
		| ShiftToken::PrimeSabacc => vec![TokenFxAnchor::Global],
	}
}

fn token_fx_global_anchor(layout: &Layout) -> [f32; 2] {
	layout.map([layout.center_x, 22.0])
}

fn token_fx_anchor(layout: &Layout, anchor: TokenFxAnchor) -> Option<[f32; 2]> {
	match anchor {
		TokenFxAnchor::Player(seat) => {
			let metrics = PanelMetrics::from_seat(layout, seat)?;
			Some(layout.map(metrics.center))
		}
		TokenFxAnchor::Global => Some(token_fx_global_anchor(layout)),
	}
}

fn token_reveal_anchor(layout: &Layout, actor: PlayerId) -> Option<[f32; 2]> {
	let metrics = PanelMetrics::from_seat(layout, actor)?;
	let center = layout.map(metrics.center);
	let offset = if metrics.compact {
		layout.sc(metrics.half[1] + 30.0)
	} else {
		-layout.sc(metrics.half[1] + 34.0)
	};
	Some([center[0], center[1] + offset])
}

fn token_reveal_badge_center(layout: &Layout, reveal_center: [f32; 2], scale: f32) -> [f32; 2] {
	[reveal_center[0], reveal_center[1] - layout.sc(8.0) * scale]
}

fn draw_token_reveal_plate(
	shapes: &mut Vec<Shape>,
	texts: &mut Vec<SceneText>,
	layout: &Layout,
	center: [f32; 2],
	token: ShiftToken,
	alpha: f32,
	scale: f32,
) {
	if alpha <= 0.001 {
		return;
	}
	let name = token.name();
	let font = layout.font(11.0) * scale;
	let text_width = name.chars().count() as f32 * font * 0.56;
	let plate_width = text_width.max(layout.sc(36.0) * scale) + layout.sc(14.0) * scale;
	let plate_height = layout.sc(48.0) * scale;
	shapes.push(Shape::rect(
		center,
		[plate_width + 2.0, plate_height + 2.0],
		layout.sc(10.0) * scale,
		GOLD_DIM.with_alpha(0.45 * alpha),
	));
	shapes.push(Shape::rect(
		center,
		[plate_width, plate_height],
		layout.sc(9.0) * scale,
		Color::rgba(0.055, 0.07, 0.11, 0.94 * alpha),
	));
	texts.push(SceneText::new(
		[center[0], center[1] + layout.sc(16.0) * scale],
		name,
		font,
		CREAM.with_alpha(alpha),
		Align2::CENTER_CENTER,
	));
}

fn draw_token_fx(
	shapes: &mut Vec<Shape>,
	texts: &mut Vec<SceneText>,
	layout: &Layout,
	now: Instant,
	fx: &TokenFx,
) {
	let Some(reveal_center) = token_reveal_anchor(layout, fx.actor) else {
		return;
	};
	let elapsed = now.duration_since(fx.started).as_secs_f32();
	let badge_font = layout.font(8.0).max(7.0);
	if let Some(fly_started) = fx.fly_started {
		let fly_elapsed = now.duration_since(fly_started).as_secs_f32();
		let fly = (fly_elapsed / outline::OUTLINE_SECONDS).clamp(0.0, 1.0);
		let eased = outline::smoothstep(fly);
		let plate_alpha = (1.0 - outline::smoothstep((fly * 4.0).min(1.0))).clamp(0.0, 1.0);
		draw_token_reveal_plate(shapes, texts, layout, reveal_center, fx.token, plate_alpha, 1.0);
		let start = token_reveal_badge_center(layout, reveal_center, 1.0);
		let targets: Vec<[f32; 2]> = (
			fx
			. destinations
			. iter()
			. filter_map(|destination| token_fx_anchor(layout, *destination))
			. collect()
		);
		if targets.is_empty() {
			draw_token_badge(
				shapes,
				texts,
				start,
				layout.sc(13.0),
				fx.token,
				1.0 - eased,
				badge_font,
			);
			return;
		}
		let fade = (
			1.0 - outline::smoothstep(((fly - 0.78) / 0.22).clamp(0.0, 1.0))
		);
		for target in targets {
			let center = [
				start[0] + (target[0] - start[0]) * eased,
				start[1] + (target[1] - start[1]) * eased
					- layout.sc(16.0) * (PI * eased).sin(),
			];
			let radius = layout.sc(13.0) * (1.0 - 0.2 * eased);
			draw_token_badge(shapes, texts, center, radius, fx.token, fade, badge_font);
		}
	} else {
		let reveal = (elapsed / TOKEN_REVEAL_SECONDS).clamp(0.0, 1.0);
		let eased = outline::smoothstep(reveal);
		let scale = 0.7 + 0.3 * eased;
		let alpha = eased.max(0.001);
		draw_token_reveal_plate(shapes, texts, layout, reveal_center, fx.token, alpha, scale);
		let badge_center = token_reveal_badge_center(layout, reveal_center, scale);
		draw_token_badge(
			shapes,
			texts,
			badge_center,
			layout.sc(13.0) * scale,
			fx.token,
			alpha,
			badge_font,
		);
	}
}

fn token_fx_deadline(fx: &TokenFx) -> Instant {
	let reveal_hold = TOKEN_REVEAL_SECONDS + TOKEN_HOLD_SECONDS;
	if fx.prime_pending && fx.fly_started.is_none() && fx.impact_started.is_none() {
		fx.started + Duration::from_secs_f32(reveal_hold)
	} else if let Some(impact_started) = fx.impact_started {
		impact_started + Duration::from_secs_f32(TOKEN_IMPACT_SECONDS)
	} else if let Some(fly_started) = fx.fly_started {
		fly_started + Duration::from_secs_f32(outline::OUTLINE_SECONDS + TOKEN_IMPACT_SECONDS)
	} else {
		let full = reveal_hold + outline::OUTLINE_SECONDS + TOKEN_IMPACT_SECONDS;
		fx.started + Duration::from_secs_f32(full)
	}
}

fn draw_global_impact(shapes: &mut Vec<Shape>, layout: &Layout, now: Instant, started: Instant) {
	let elapsed = now.duration_since(started).as_secs_f32();
	let progress = (elapsed / TOKEN_IMPACT_SECONDS).clamp(0.0, 1.0);
	let alpha = (1.0 - outline::smoothstep(progress)) * 0.55;
	if alpha <= 0.001 {
		return;
	}
	let center = token_fx_global_anchor(layout);
	let radius = layout.sc(18.0 + 22.0 * progress);
	shapes.push(Shape::ellipse(center, [radius, radius * 0.62], GOLD.with_alpha(alpha)));
}

fn opponent_card_center(layout: &Layout, panel_center: [f32; 2], family: Family, outside: bool) -> [f32; 2] {
	let direction = match family {
		Family::Sand => -1.0,
		Family::Blood => 1.0,
	};
	let offset = if outside {
		layout.opponent_outside_offset
	} else {
		layout.opponent_inside_offset
	};
	layout.map([
		panel_center[0] + direction * offset,
		panel_center[1] - layout.opponent_card_y_offset,
	])
}

fn opponent_card_size(layout: &Layout) -> [f32; 2] {
	[
		layout.sc(layout.opponent_card_size_base[0]),
		layout.sc(layout.opponent_card_size_base[1]),
	]
}

fn draw_card_flight(
	shapes: &mut Vec<Shape>,
	texts: &mut Vec<SceneText>,
	layout: &Layout,
	outlines: &Outlines,
	pulse: f32,
	ui_scale: f32,
	now: Instant,
	flight: &CardFlight,
	style: CardStyle,
) {
	let progress = flight.progress(now);
	if progress >= 1.0 {
		return;
	}
	let Some((from_center, from_size)) = layout.slot_rect(flight.from) else {
		return;
	};
	let Some((to_center, to_size)) = layout.slot_rect(flight.to) else {
		return;
	};
	let eased = outline::smoothstep(progress);
	let center = [
		from_center[0] + (to_center[0] - from_center[0]) * eased,
		from_center[1] + (to_center[1] - from_center[1]) * eased
			- layout.sc(flight.arc) * (PI * eased).sin(),
	];
	let size = [
		from_size[0] + (to_size[0] - from_size[0]) * eased,
		from_size[1] + (to_size[1] - from_size[1]) * eased,
	];
	let fade = if flight.fade_out && progress > 0.82 {
		1.0 - outline::smoothstep((progress - 0.82) / 0.18)
	} else {
		1.0
	};
	let outline_strength = flight.outline.strength(outlines) * fade;
	let shadow_alpha = (fade - outline_strength).max(0.0);
	draw_card_shadow(shapes, center, size, shadow_alpha);
	outline::draw_card(
		shapes,
		center,
		size,
		outline_strength,
		pulse,
		layout.s,
	);
	let from_up = if flight.from_face_up { 1.0 } else { 0.0 };
	let to_up = if flight.to_face_up { 1.0 } else { 0.0 };
	let face_up = from_up + (to_up - from_up) * eased;
	if face_up > 0.001 {
		draw_card_body(
			shapes,
			texts,
			center,
			size,
			Some(flight.card),
			true,
			fade * face_up,
			1.0,
			ui_scale,
			style,
		);
	}
	if face_up < 0.999 {
		draw_card_body(
			shapes,
			texts,
			center,
			size,
			Some(flight.card),
			false,
			fade * (1.0 - face_up),
			1.0,
			ui_scale,
			style,
		);
	}
}

fn pile_source(index: usize) -> PileSource {
	PileSource { family: PILE_FAMILIES[index], kind: PILE_KINDS[index] }
}

fn legal_pile(view: &PlayerView, source: PileSource) -> bool {
	view.legal_draw(source)
	&& !matches!(view.phase, ViewPhase::TokenPick | ViewPhase::RoundEnd | ViewPhase::GameOver)
}

fn hovered_pile(layout: &Layout, view: &PlayerView, pointer: [f32; 2]) -> Option<usize> {
	for (index, slot) in layout.piles.iter().enumerate() {
		if layout.pile_hit(slot, pointer) && legal_pile(view, pile_source(index)) {
			return Some(index);
		}
	}
	None
}

fn snapshot_discards(view: &PlayerView) -> [HeldDiscard; 2] {
	let snapshot = |family: Family| {
		let pile = view.piles.family(family);
		HeldDiscard { top: pile.discard_top, count: pile.discard_count }
	};
	[snapshot(Family::Sand), snapshot(Family::Blood)]
}

fn pile_accepting_flight(flights: &[CardFlight], source: PileSource) -> bool {
	flights
	. iter()
	. any(|flight| flight.to == CardSlot::Pile(source))
}

fn pile_index_for(source: PileSource) -> usize {
	for index in 0..4 {
		if PILE_FAMILIES[index] == source.family && PILE_KINDS[index] == source.kind {
			return index;
		}
	}
	0
}

fn discard_hover_slot(layout: &Layout, view: &PlayerView, pointer: [f32; 2]) -> Option<usize> {
	let family = match &view.phase {
		ViewPhase::Discard { family, .. } => *family,
		_ => return None,
	};
	if view.active != Some(view.you) || view.pending_draw.is_none() {
		return None;
	}
	if layout.hand_hit(layout.outside_hand_base_center(family), pointer) {
		return Some(2);
	}
	if layout.hand_hit(layout.hand_base_center(family), pointer) {
		return Some(family.index());
	}
	None
}

fn flight_progress(started: Instant, now: Instant) -> f32 {
	flight_progress_duration(started, now, outline::OUTLINE_SECONDS)
}

fn flight_progress_duration(started: Instant, now: Instant, duration: f32) -> f32 {
	(now.duration_since(started).as_secs_f32() / duration).clamp(0.0, 1.0)
}

fn click_pointer(ctx: &Context) -> Option<[f32; 2]> {
	let click = ctx.input(|input| {
		if input.pointer.primary_released() && !input.pointer.is_decidedly_dragging() {
			input.pointer.interact_pos()
		} else {
			None
		}
	});
	let pos = click?;
	Some([pos.x, pos.y])
}

fn advance_toward(current: f32, target: f32, step: f32) -> f32 {
	if current < target {
		(current + step).min(target)
	} else if current > target {
		(current - step).max(target)
	} else {
		current
	}
}

fn pile_hover_label(index: usize, free_draw: bool) -> String {
	let family = match PILE_FAMILIES[index] {
		Family::Sand => "Sand",
		Family::Blood => "Blood",
	};
	let cost = if free_draw { "Free Draw" } else { "1 chip" };
	match PILE_KINDS[index] {
		PileKind::Draw => format!("Click to draw from the {family} deck ({cost})"),
		PileKind::Discard => format!("Click to take the top {family} discard ({cost})"),
	}
}

fn draw_roll_die(
	shapes: &mut Vec<Shape>,
	layout: &Layout,
	pulse: f32,
	center: [f32; 2],
	size: f32,
	value: u8,
) {
	outline::draw_rounded(shapes, center, [size, size], size * 0.18, 1.0, pulse, layout.s);
	draw_die(shapes, center, size, value, 1.0);
}

fn draw_first_pill(
	shapes: &mut Vec<Shape>,
	texts: &mut Vec<SceneText>,
	layout: &Layout,
	base_center: [f32; 2],
) {
	let center = layout.map(base_center);
	let size = [layout.sc(FIRST_PILL_SIZE[0]), layout.sc(FIRST_PILL_SIZE[1])];
	shapes.push(Shape::rect(center, size, size[1] * 0.5, GOLD));
	texts.push(SceneText::new(
		center,
		"FIRST",
		layout.font(FIRST_PILL_FONT),
		INK,
		Align2::CENTER_CENTER,
	));
}

fn winner_verb(view: &PlayerView, winners: &[PlayerId]) -> &'static str {
	if winners.len() == 1 && winners[0] != view.you {
		"wins"
	} else {
		"win"
	}
}

fn seat_label(view: &PlayerView, id: PlayerId) -> String {
	if id == view.you {
		"You".to_string()
	} else {
		format!("Seat {}", id + 1)
	}
}

fn seat_label_full(view: &PlayerView, seats: &[SeatDisplay], id: PlayerId) -> String {
	if id == view.you {
		"You".to_string()
	} else {
		seats.get(usize::from(id)).map(|info| info.name.clone()).unwrap_or_else(|| format!("Seat {}", id + 1))
	}
}

fn banner_text(line: &BannerLine, view: &PlayerView, seats: &[SeatDisplay]) -> String {
	match line {
		BannerLine::Turn { actor } => {
			if *actor == view.you {
				"Your turn".to_string()
			} else {
				format!("{}'s turn", seat_label_full(view, seats, *actor))
			}
		}
		BannerLine::Stand { actor } => {
			if *actor == view.you {
				"You are standing".to_string()
			} else {
				format!("{} is standing", seat_label_full(view, seats, *actor))
			}
		}
		BannerLine::Draw { actor, family } => {
			if *actor == view.you {
				format!("You are drawing {}", family.name())
			} else {
				format!("{} is drawing {}", seat_label_full(view, seats, *actor), family.name())
			}
		}
		BannerLine::PlayToken { actor, token, target } => {
			let base = if *actor == view.you {
				format!("You use {}", token.name())
			} else {
				format!("{} uses {}", seat_label_full(view, seats, *actor), token.name())
			};
			match target {
				Some(target) => format!("{base} against {}", seat_label_full(view, seats, *target)),
				None => base,
			}
		}
		BannerLine::ChooseDie { actor, value, prime, family } => {
			let verb = if *actor == view.you {
				format!("You pick {value}")
			} else {
				format!("{} picks {value}", seat_label_full(view, seats, *actor))
			};
			if *prime {
				format!("{verb} for Prime Sabacc")
			} else {
				let family = family.map(|family| family.name()).unwrap_or("hidden");
				format!("{verb} for the {family} Imposter")
			}
		}
		BannerLine::Discard { actor, card } => {
			let card = format!("{} {}", card.label(), card.family.name());
			if *actor == view.you {
				format!("You discard {card}")
			} else {
				format!("{} discards {card}", seat_label_full(view, seats, *actor))
			}
		}
		BannerLine::NextRound { .. } => "Next round".to_string(),
	}
}

fn hand_text(evaluation: &HandEvaluation) -> String {
	let a = evaluation.effective[0];
	let b = evaluation.effective[1];
	match evaluation.kind {
		HandKind::PureSabacc => "Pure Sabacc (0/0)".to_string(),
		HandKind::Sabacc { value } => format!("Sabacc {value}/{value}"),
		HandKind::NonSabacc { difference, .. } => format!("No pair: {a} and {b} (diff {difference})"),
	}
}

fn summary_table(
	ui: &mut egui::Ui,
	summary: &RoundSummary,
	seats: &[SeatDisplay],
	you: PlayerId,
	font: f32,
	small: f32,
) {
	let player_name = |id: PlayerId| -> String {
		if id == you {
			"YOU".to_string()
		} else {
			seats
			. get(usize::from(id))
			. map(|info| info.name.clone())
			. unwrap_or_else(|| format!("Seat {}", id + 1))
		}
	};
	if ui.available_width() < 520.0 {
		for entry in &summary.players {
			let name = player_name(entry.player);
			let name_color = if entry.winner { GOLD } else { CREAM };
			let result = if entry.winner {
				format!("WINNER, +{} pot back", entry.refund)
			} else {
				format!("loses pot, -{} tax", entry.tax)
			};
			let result_color = if entry.winner { GOOD } else { DANGER };
			egui::Frame::new()
			. fill(Color32::from_rgba_unmultiplied(24, 30, 44, 220))
			. stroke(egui::Stroke::new(1.0, c32(GOLD_DIM)))
			. corner_radius(egui::CornerRadius::same(8))
			. inner_margin(egui::Margin::symmetric(9, 6))
			. show(ui, |ui| {
				ui.set_min_width(ui.available_width());
				ui.horizontal_wrapped(|ui| {
					ui.label(RichText::new(name).size(font).strong().color(c32(name_color)));
					ui.label(
						RichText::new(format!("{} chips", entry.chips_after))
						. size(small)
						. color(c32(CREAM)),
					);
				});
				ui
				. add(
					egui::Label::new(
						RichText::new(hand_text(&entry.evaluation)).size(small).color(c32(CREAM)),
					)
					. wrap(),
				);
				ui
				. add(
					egui::Label::new(RichText::new(result).size(small).color(c32(result_color)))
					. wrap(),
				);
			});
			ui.add_space(5.0);
		}
	} else {
		egui::Grid::new("summary_grid")
		. num_columns(4)
		. spacing([14.0, 6.0])
		. striped(true)
		. show(ui, |ui| {
			ui.label(RichText::new("Player").size(small).color(c32(TEXT_DIM)));
			ui.label(RichText::new("Hand").size(small).color(c32(TEXT_DIM)));
			ui.label(RichText::new("Chips").size(small).color(c32(TEXT_DIM)));
			ui.label(RichText::new("Result").size(small).color(c32(TEXT_DIM)));
			ui.end_row();
			for entry in &summary.players {
				let name = player_name(entry.player);
				let name_color = if entry.winner { GOLD } else { CREAM };
				ui.label(RichText::new(name).size(font).strong().color(c32(name_color)));
				ui.label(RichText::new(hand_text(&entry.evaluation)).size(small).color(c32(CREAM)));
				ui.label(RichText::new(format!("{}", entry.chips_after)).size(font).color(c32(CREAM)));
				let result = if entry.winner {
					format!("WINNER, +{} pot back", entry.refund)
				} else {
					format!("loses pot, -{} tax", entry.tax)
				};
				let result_color = if entry.winner { GOOD } else { DANGER };
				ui.label(RichText::new(result).size(small).color(c32(result_color)));
				ui.end_row();
			}
		});
	}
	ui.add_space(4.0);
	let eliminated: Vec<String> = (
		summary
		. eliminated_this_round
		. iter()
		. map(|id| {
			if *id == you {
				"You".to_string()
			} else {
				seats
				. get(usize::from(*id))
				. map(|info| info.name.clone())
				. unwrap_or_else(|| format!("Seat {}", id + 1))
			}
		})
		. collect()
	);
	if !eliminated.is_empty() {
		ui.label(RichText::new(format!(
			"Out of chips: {}",
			eliminated.join(", "),
		)).size(small).color(c32(DANGER)));
	}
}

fn summary_effects_text(summary: &RoundSummary) -> String {
	let mut parts: Vec<String> = Vec::new();
	if summary.effects.markdown {
		parts.push("Markdown".to_string());
	}
	if summary.effects.cook_books {
		parts.push("Cook the Books".to_string());
	}
	if summary.effects.major_fraud {
		parts.push("Major Fraud".to_string());
	}
	if let Some(value) = summary.effects.prime_sabacc {
		parts.push(format!("Prime {value}/{value}"));
	}
	if parts.is_empty() {
		String::new()
	} else {
		format!("Effects at reveal: {}", parts.join(", "))
	}
}

#[cfg(test)]
mod tests {
	use kessel_core::GameConfig;
	use kessel_core::GameState;

	use super::*;

	fn banner_fixture() -> (PlayerView, Vec<SeatDisplay>) {
		let game = GameState::new(GameConfig::default(), 1).expect("game");
		let view = game.view_for(0).expect("view");
		let seats = vec![
			SeatDisplay { name: "You".to_string(), is_bot: false, connected: true },
			SeatDisplay { name: "Bot 2".to_string(), is_bot: true, connected: true },
		];
		(view, seats)
	}

	#[test]
	fn animation_deadline_waits_for_longest_effect() {
		let session = TableSession::solo(GameConfig::default(), 1, 0).expect("solo");
		let mut screen = TableScreen::new(session);
		let view = screen.session.view.clone();
		let now = Instant::now();
		assert_eq!(screen.animation_deadline(&view, now), None);
		screen.card_flights.push(CardFlight {
			card: Card::number(Family::Sand, 1),
			from: CardSlot::Pile(PileSource { family: Family::Sand, kind: PileKind::Draw }),
			to: CardSlot::HandOutside(Family::Sand),
			from_face_up: false,
			to_face_up: true,
			fade_out: false,
			arc: 0.0,
			delay: CHIP_FLIGHT_SECONDS,
			outline: FlightOutline::None,
			started: now,
		});
		screen.chip_flights.push(ChipFlight { seat: 0, started: now });
		let card_end = now + Duration::from_secs_f32(CHIP_FLIGHT_SECONDS + outline::OUTLINE_SECONDS);
		assert_eq!(screen.animation_deadline(&view, now), Some(card_end));
		screen.card_flights.clear();
		screen.chip_flights.clear();
		screen.token_fx = Some(TokenFx {
			seq: 1,
			token: ShiftToken::FreeDraw,
			actor: 0,
			destinations: Vec::new(),
			started: now,
			fly_started: None,
			impact_started: None,
			prime_pending: false,
		});
		let full_seconds = (
			TOKEN_REVEAL_SECONDS
			+ TOKEN_HOLD_SECONDS
			+ outline::OUTLINE_SECONDS
			+ TOKEN_IMPACT_SECONDS
		);
		let full_end = now + Duration::from_secs_f32(full_seconds);
		assert_eq!(screen.animation_deadline(&view, now), Some(full_end));
		screen.token_fx = Some(TokenFx {
			seq: 2,
			token: ShiftToken::PrimeSabacc,
			actor: 0,
			destinations: Vec::new(),
			started: now,
			fly_started: None,
			impact_started: None,
			prime_pending: true,
		});
		let reveal_end = now + Duration::from_secs_f32(TOKEN_REVEAL_SECONDS + TOKEN_HOLD_SECONDS);
		assert_eq!(screen.animation_deadline(&view, now), Some(reveal_end));
		screen.token_fx = Some(TokenFx {
			seq: 2,
			token: ShiftToken::PrimeSabacc,
			actor: 0,
			destinations: Vec::new(),
			started: now,
			fly_started: Some(now),
			impact_started: None,
			prime_pending: false,
		});
		let fly_end = now + Duration::from_secs_f32(outline::OUTLINE_SECONDS + TOKEN_IMPACT_SECONDS);
		assert_eq!(screen.animation_deadline(&view, now), Some(fly_end));
		let impact_started = now + Duration::from_millis(100);
		screen.token_fx.as_mut().expect("token fx").impact_started = Some(impact_started);
		let impact_end = impact_started + Duration::from_secs_f32(TOKEN_IMPACT_SECONDS);
		assert_eq!(screen.animation_deadline(&view, now), Some(impact_end));
		screen.token_fx = None;
		let mut reveal_view = view;
		reveal_view.phase = ViewPhase::Reveal;
		screen.session.last_change = now;
		screen.session.reveal_started = Some(now);
		let flip_end = now + Duration::from_secs_f32(REVEAL_FLIP_SECONDS);
		assert_eq!(screen.animation_deadline(&reveal_view, now), Some(flip_end));
		screen.session.reveal_started = None;
		let pop_end = now + Duration::from_secs_f32(DIE_POP_SECONDS);
		assert_eq!(screen.animation_deadline(&reveal_view, now), Some(pop_end));
	}

	#[test]
	fn banner_text_uses_second_person_for_you_and_names_for_others() {
		let (view, seats) = banner_fixture();
		let cases = [
			(BannerLine::Turn { actor: 0 }, "Your turn"),
			(BannerLine::Turn { actor: 1 }, "Bot 2's turn"),
			(BannerLine::Stand { actor: 0 }, "You are standing"),
			(BannerLine::Stand { actor: 1 }, "Bot 2 is standing"),
			(BannerLine::Draw { actor: 0, family: Family::Blood }, "You are drawing Blood"),
			(BannerLine::Draw { actor: 1, family: Family::Sand }, "Bot 2 is drawing Sand"),
			(
				BannerLine::PlayToken {
					actor: 1,
					token: ShiftToken::TargetAudit,
					target: Some(0),
				},
				"Bot 2 uses Target Audit against You",
			),
			(
				BannerLine::PlayToken { actor: 0, token: ShiftToken::FreeDraw, target: None },
				"You use Free Draw",
			),
			(
				BannerLine::ChooseDie { actor: 0, value: 5, prime: true, family: None },
				"You pick 5 for Prime Sabacc",
			),
			(
				BannerLine::ChooseDie {
					actor: 1,
					value: 4,
					prime: false,
					family: Some(Family::Blood),
				},
				"Bot 2 picks 4 for the Blood Imposter",
			),
			(
				BannerLine::Discard { actor: 1, card: Card::number(Family::Sand, 2) },
				"Bot 2 discards 2 Sand",
			),
			(BannerLine::NextRound { actor: 0 }, "Next round"),
		];
		for (line, expected) in cases {
			assert_eq!(banner_text(&line, &view, &seats), expected);
		}
	}
	#[test]
	fn layout_respects_safe_insets_and_touch_targets() {
		let (view, _) = banner_fixture();
		let insets = ui::Insets { left: 28.0, top: 4.0, right: 36.0, bottom: 8.0 };
		let phone = Layout::new(&view, Viewport::new([800.0, 360.0], insets, true));
		assert!(phone.compact);
		let origin = phone.map([0.0, 0.0]);
		assert_eq!(origin[0], 28.0 + (736.0 - 1000.0 * phone.s) * 0.5);
		assert_eq!(origin[1], 4.0 + (348.0 - 640.0 * phone.s) * 0.5);
		assert_eq!(phone.action_button_height(), 44.0);
		assert_eq!(phone.top_button_height(), 44.0);
		assert!(phone.font(9.0) >= 10.5);
		let desktop = Layout::new(&view, Viewport::new([1280.0, 760.0], ui::Insets::default(), false));
		assert!(!desktop.compact);
		assert_eq!(desktop.action_button_height(), (36.0 * desktop.s).max(26.0));
		assert_eq!(desktop.top_button_height(), 0.0);
	}
	#[test]
	fn portrait_layout_keeps_hand_at_the_bottom_inside_safe_width() {
		let (view, _) = banner_fixture();
		let insets = ui::Insets { left: 20.0, top: 12.0, right: 24.0, bottom: 16.0 };
		let viewport = Viewport::new([393.0, 807.0], insets, true);
		let layout = Layout::new(&view, viewport);
		assert!(layout.portrait);
		assert_eq!(layout.s, viewport.content_size()[0] / 420.0);
		let sand = layout.hand_base_center(Family::Sand);
		let blood = layout.hand_base_center(Family::Blood);
		assert!(sand[1] > layout.piles[0].center[1]);
		assert!(sand[0] < blood[0]);
		let half_width = layout.hand_card_size_base[0] * 0.5;
		let outside_sand = layout.outside_hand_base_center(Family::Sand);
		let outside_blood = layout.outside_hand_base_center(Family::Blood);
		assert!(outside_sand[0] - half_width >= 0.0);
		assert!(outside_blood[0] + half_width <= 420.0);
		let hand_bottom = insets.top + (sand[1] + layout.hand_card_size_base[1] * 0.5) * layout.s;
		let content_bottom = insets.top + viewport.content_size()[1];
		assert!(hand_bottom < content_bottom - 100.0);
		let top = insets.top + (layout.opponents[0].center[1] - layout.opponents[0].half[1]) * layout.s;
		assert!(top >= insets.top + 100.0);
	}
	#[test]
	fn back_closes_overlays_before_asking_to_leave() {
		let session = TableSession::solo(GameConfig::default(), 1, 0).expect("solo");
		let mut screen = TableScreen::new(session);
		let finish = |screen: &mut TableScreen| {
			screen.advance_overlay_animation(Instant::now() + Duration::from_secs(2));
		};
		screen.token_panel = true;
		screen.handle_back();
		assert!(screen.token_panel, "panel stays visible while closing animates");
		assert!(!screen.leave_confirm);
		finish(&mut screen);
		assert!(!screen.token_panel);
		screen.show_rules = true;
		screen.handle_back();
		assert!(screen.show_rules);
		finish(&mut screen);
		assert!(!screen.show_rules);
		assert!(!screen.leave_confirm);
		screen.handle_back();
		assert!(screen.leave_confirm);
		assert!(!screen.leave_requested);
		finish(&mut screen);
		assert!(screen.leave_confirm, "opening animation settles open");
		screen.handle_back();
		finish(&mut screen);
		assert!(!screen.leave_confirm);
		assert!(!screen.leave_requested);
	}

	#[test]
	fn predictive_back_previews_overlay_reverse_and_default_leave_open() {
		let session = TableSession::solo(GameConfig::default(), 1, 0).expect("solo");
		let mut screen = TableScreen::new(session);
		let finish = |screen: &mut TableScreen| {
			screen.advance_overlay_animation(Instant::now() + Duration::from_secs(2));
		};
		screen.open_overlay(OverlayKind::TokenPanel);
		finish(&mut screen);
		assert!(screen.token_panel);
		screen.predictive_back_started(TableBackContext::TokenPanel, 0.0);
		assert!((screen.overlay_visual(OverlayKind::TokenPanel) - 1.0).abs() < 0.001);
		screen.predictive_back_progress(1.0);
		assert!(screen.overlay_visual(OverlayKind::TokenPanel) < 0.001);
		screen.predictive_back_cancelled();
		finish(&mut screen);
		assert!(screen.token_panel);
		assert!((screen.overlay_visual(OverlayKind::TokenPanel) - 1.0).abs() < 0.001);
		screen.predictive_back_started(TableBackContext::TokenPanel, 1.0);
		screen.predictive_back_invoked();
		finish(&mut screen);
		assert!(!screen.token_panel);

		screen.predictive_back_started(TableBackContext::Default, 0.0);
		assert!(screen.leave_confirm);
		assert!(screen.overlay_visual(OverlayKind::LeaveConfirm) < 0.001);
		screen.predictive_back_progress(1.0);
		assert!((screen.overlay_visual(OverlayKind::LeaveConfirm) - 1.0).abs() < 0.001);
		screen.predictive_back_invoked();
		finish(&mut screen);
		assert!(screen.leave_confirm, "invoked default back leaves confirmation open");
	}
	#[test]
	fn incoming_flight_targets_only_its_pile() {
		let discard = PileSource { family: Family::Sand, kind: PileKind::Discard };
		let draw = PileSource { family: Family::Blood, kind: PileKind::Draw };
		let flight = CardFlight {
			card: Card::number(Family::Sand, 1),
			from: CardSlot::HandInside(Family::Sand),
			to: CardSlot::Pile(discard),
			from_face_up: true,
			to_face_up: true,
			fade_out: true,
			arc: 18.0,
			delay: 0.0,
			outline: FlightOutline::None,
			started: Instant::now(),
		};
		assert!(pile_accepting_flight(&[flight], discard));
		assert!(!pile_accepting_flight(&[], discard));
		let other = CardFlight {
			card: Card::number(Family::Blood, 2),
			from: CardSlot::Pile(draw),
			to: CardSlot::HandInside(Family::Blood),
			from_face_up: false,
			to_face_up: true,
			fade_out: false,
			arc: 4.0,
			delay: 0.0,
			outline: FlightOutline::None,
			started: Instant::now(),
		};
		assert!(!pile_accepting_flight(&[other], discard));
	}
	#[test]
	fn portrait_chip_animation_uses_drawn_horizontal_tile_centres() {
		let (view, _) = banner_fixture();
		let insets = ui::Insets { left: 20.0, top: 12.0, right: 24.0, bottom: 16.0 };
		let viewport = Viewport::new([393.0, 807.0], insets, true);
		let layout = Layout::new(&view, viewport);
		let (own_hand, own_pot, own_radius) = layout.portrait_chip_tiles(view.you).expect("own tiles");
		assert_eq!(own_hand[1], own_pot[1]);
		assert!(own_hand[0] < own_pot[0]);
		assert_eq!(
			own_pot[0] - own_hand[0],
			PORTRAIT_OWN_CHIP_TILE_SIZE[0] + PORTRAIT_OWN_CHIP_GAP,
		);
		assert_eq!(own_radius, PORTRAIT_OWN_CHIP_TILE_SIZE[1] * 0.19);
		let opponent = layout.opponents[0].player;
		let (hand, pot, radius) = layout.portrait_chip_tiles(opponent).expect("opponent tiles");
		assert_eq!(hand[1], pot[1]);
		assert!(hand[0] < pot[0]);
		assert_eq!(
			pot[0] - hand[0],
			PORTRAIT_OPPONENT_CHIP_TILE_SIZE[0] + PORTRAIT_OPPONENT_CHIP_GAP,
		);
		assert_eq!(radius, PORTRAIT_OPPONENT_CHIP_TILE_SIZE[1] * 0.19);
		assert_eq!(layout.portrait_chip_tiles(99), None);
		assert_eq!(animated_chip_counts(6, 0, true), (7, 0));
		assert_eq!(animated_chip_counts(5, 1, true), (6, 0));
		assert_eq!(animated_chip_counts(5, 1, false), (5, 1));
	}
	#[test]
	fn discard_hold_keeps_previous_card_or_empty_pile_during_flight() {
		let session = TableSession::solo(GameConfig::default(), 1, 0).expect("solo");
		let mut screen = TableScreen::new(session);
		let old_card = Card::number(Family::Sand, 4);
		screen.last_seen_piles[Family::Sand.index()] = HeldDiscard {
			top: Some(old_card),
			count: 3,
		};
		screen.last_seen_piles[Family::Blood.index()] = HeldDiscard { top: None, count: 0 };
		let discard = |family: Family| PileSource { family, kind: PileKind::Discard };
		screen.card_flights.push(CardFlight {
			card: old_card,
			from: CardSlot::HandInside(Family::Sand),
			to: CardSlot::Pile(discard(Family::Sand)),
			from_face_up: true,
			to_face_up: true,
			fade_out: true,
			arc: 18.0,
			delay: 0.0,
			outline: FlightOutline::None,
			started: Instant::now(),
		});
		screen.update_discard_holds();
		let held = screen.discard_hold[Family::Sand.index()].expect("sand held");
		assert_eq!(held.top, Some(old_card));
		assert_eq!(held.count, 3);
		assert!(screen.discard_hold[Family::Blood.index()].is_none());
		screen.card_flights.clear();
		screen.update_discard_holds();
		assert!(screen.discard_hold[Family::Sand.index()].is_none());
		// An empty previous pile still holds an empty snapshot while its card arrives.
		screen.last_seen_piles[Family::Blood.index()] = HeldDiscard { top: None, count: 0 };
		screen.card_flights.push(CardFlight {
			card: Card::number(Family::Blood, 2),
			from: CardSlot::HandInside(Family::Blood),
			to: CardSlot::Pile(discard(Family::Blood)),
			from_face_up: true,
			to_face_up: true,
			fade_out: true,
			arc: 18.0,
			delay: 0.0,
			outline: FlightOutline::None,
			started: Instant::now(),
		});
		screen.update_discard_holds();
		let held = screen.discard_hold[Family::Blood.index()].expect("blood held");
		assert_eq!(held.top, None);
		assert_eq!(held.count, 0);
	}

	fn shape_color(shape: &Shape) -> Color {
		match shape {
			Shape::RoundRect { color, .. }
			| Shape::Ellipse { color, .. }
			| Shape::Segment { color, .. }
			| Shape::Polygon { color, .. }
			| Shape::CircleCap { color, .. } => *color,
		}
	}

	fn color_shapes(out: &SceneOut, color: Color) -> usize {
		out
		. shapes
		. iter()
		. filter(|shape| shape_color(shape) == color)
		. count()
	}

	#[test]
	fn family_card_back_placeholder_only_renders_for_empty_piles() {
		let (mut view, seats) = banner_fixture();
		let session = TableSession::solo(GameConfig::default(), 1, 0).expect("solo");
		let screen = TableScreen::new(session);
		let viewport = Viewport::new([1280.0, 760.0], ui::Insets::default(), false);
		let now = Instant::now();
		view.piles.sand.draw_count = 2;
		view.piles.sand.discard_count = 1;
		view.piles.sand.discard_top = Some(Card::number(Family::Sand, 4));
		view.piles.blood.draw_count = 1;
		view.piles.blood.discard_count = 1;
		view.piles.blood.discard_top = Some(Card::number(Family::Blood, 2));
		let layout = Layout::new(&view, viewport);
		let mut out = SceneOut::default();
		screen.build_scene(&mut out, &layout, &view, &seats, now, CardStyle::Reference);
		let full_sand = color_shapes(&out, CARD_BACK_SAND);
		let full_blood = color_shapes(&out, CARD_BACK_BLOOD);
		assert!(out.texts.iter().all(|text| text.text != "EMPTY"));

		view.piles.sand.draw_count = 0;
		view.piles.sand.discard_count = 0;
		view.piles.sand.discard_top = None;
		view.piles.blood.draw_count = 0;
		view.piles.blood.discard_count = 0;
		view.piles.blood.discard_top = None;
		let layout = Layout::new(&view, viewport);
		let mut out = SceneOut::default();
		screen.build_scene(&mut out, &layout, &view, &seats, now, CardStyle::Reference);
		assert_eq!(color_shapes(&out, CARD_BACK_SAND) - full_sand, 11);
		assert_eq!(color_shapes(&out, CARD_BACK_BLOOD) - full_blood, 11);
		assert!(out.texts.iter().all(|text| text.text != "EMPTY"));
	}

	#[test]
	fn first_pill_marks_only_the_round_starting_player() {
		let (mut view, seats) = banner_fixture();
		let session = TableSession::solo(GameConfig::default(), 1, 0).expect("solo");
		let screen = TableScreen::new(session);
		let now = Instant::now();
		let desktop = Viewport::new([1280.0, 760.0], ui::Insets::default(), false);
		view.starting_player = 1;
		let layout = Layout::new(&view, desktop);
		let mut out = SceneOut::default();
		screen.build_scene(&mut out, &layout, &view, &seats, now, CardStyle::Reference);
		let firsts: Vec<&SceneText> = out.texts.iter().filter(|text| text.text == "FIRST").collect();
		assert_eq!(firsts.len(), 1);
		let slot = layout.opponents.iter().find(|slot| slot.player == 1).expect("opponent");
		let opponent_pos = layout.map([
			slot.center[0] - slot.half[0] + FIRST_PILL_INSET[0],
			slot.center[1] - slot.half[1] + FIRST_PILL_INSET[1],
		]);
		assert!((firsts[0].pos[0] - opponent_pos[0]).abs() < 0.01);
		assert!((firsts[0].pos[1] - opponent_pos[1]).abs() < 0.01);

		view.starting_player = view.you;
		let layout = Layout::new(&view, desktop);
		let mut out = SceneOut::default();
		screen.build_scene(&mut out, &layout, &view, &seats, now, CardStyle::Reference);
		let firsts: Vec<&SceneText> = out.texts.iter().filter(|text| text.text == "FIRST").collect();
		assert_eq!(firsts.len(), 1);
		let metrics = PanelMetrics::from_seat(&layout, view.you).expect("own panel");
		let own_pos = layout.map([
			metrics.left() + FIRST_PILL_INSET[0],
			metrics.top() + FIRST_PILL_INSET[1],
		]);
		assert!((firsts[0].pos[0] - own_pos[0]).abs() < 0.01);
		assert!((firsts[0].pos[1] - own_pos[1]).abs() < 0.01);

		let insets = ui::Insets { left: 20.0, top: 12.0, right: 24.0, bottom: 16.0 };
		let portrait = Viewport::new([393.0, 807.0], insets, true);
		let layout = Layout::new(&view, portrait);
		let mut out = SceneOut::default();
		screen.build_scene(&mut out, &layout, &view, &seats, now, CardStyle::Reference);
		let firsts: Vec<&SceneText> = out.texts.iter().filter(|text| text.text == "FIRST").collect();
		assert_eq!(firsts.len(), 1);
		let own_pos = layout.map([142.0, layout.own_chips_center[1]]);
		assert!((firsts[0].pos[0] - own_pos[0]).abs() < 0.01);
		assert!((firsts[0].pos[1] - own_pos[1]).abs() < 0.01);

		view.starting_player = 1;
		let layout = Layout::new(&view, portrait);
		let mut out = SceneOut::default();
		screen.build_scene(&mut out, &layout, &view, &seats, now, CardStyle::Reference);
		let firsts: Vec<&SceneText> = out.texts.iter().filter(|text| text.text == "FIRST").collect();
		assert_eq!(firsts.len(), 1);
		let slot = layout.opponents.iter().find(|slot| slot.player == 1).expect("opponent");
		let opponent_pos = layout.map([
			slot.center[0] - slot.half[0] + FIRST_PILL_INSET[0],
			slot.center[1] - slot.half[1] + FIRST_PILL_INSET[1],
		]);
		assert!((firsts[0].pos[0] - opponent_pos[0]).abs() < 0.01);
		assert!((firsts[0].pos[1] - opponent_pos[1]).abs() < 0.01);
	}

	#[test]
	fn visible_token_hits_match_layout_and_exclude_hidden_tokens() {
		let (mut view, _) = banner_fixture();
		let me = usize::from(view.you);
		view.your_tokens = vec![ShiftToken::Refund, ShiftToken::Markdown];
		view.players[me].played_tokens = vec![ShiftToken::Embargo];
		view.players[1].played_tokens = vec![ShiftToken::MajorFraud];
		view.players[1].tokens_left = 2;

		let desktop = Viewport::new([1280.0, 760.0], ui::Insets::default(), false);
		let layout = Layout::new(&view, desktop);
		let hits = visible_token_hits(&layout, &view);
		assert_eq!(hits.len(), 4);
		let own: Vec<ShiftToken> = (
			hits
			. iter()
			. filter(|hit| hit.seat == view.you)
			. map(|hit| hit.token)
			. collect()
		);
		assert_eq!(own, vec![ShiftToken::Refund, ShiftToken::Markdown, ShiftToken::Embargo]);
		let opponent: Vec<ShiftToken> = (
			hits
			. iter()
			. filter(|hit| hit.seat == 1)
			. map(|hit| hit.token)
			. collect()
		);
		assert_eq!(opponent, vec![ShiftToken::MajorFraud]);
		for hit in &hits {
			let found = token_hit_at(&layout, &view, hit.center).expect("token hit");
			assert_eq!(found.seat, hit.seat);
			assert_eq!(found.token, hit.token);
		}
		let opponent_metrics = PanelMetrics::from_seat(&layout, 1).expect("opponent panel");
		let hidden_desktop = layout.map(opponent_metrics.token_slot_center(1));
		assert!(token_hit_at(&layout, &view, hidden_desktop).is_none());

		let insets = ui::Insets { left: 20.0, top: 12.0, right: 24.0, bottom: 16.0 };
		let portrait = Viewport::new([393.0, 807.0], insets, true);
		let layout = Layout::new(&view, portrait);
		let hits = visible_token_hits(&layout, &view);
		assert_eq!(hits.len(), 4);
		for hit in &hits {
			let found = token_hit_at(&layout, &view, hit.center).expect("portrait token hit");
			assert_eq!(found.seat, hit.seat);
			assert_eq!(found.token, hit.token);
		}
		let slot = layout.opponents.iter().find(|slot| slot.player == 1).expect("opponent");
		let hidden_portrait = layout.map([slot.center[0], slot.center[1] + 46.0]);
		assert!(token_hit_at(&layout, &view, hidden_portrait).is_none());
	}

	#[test]
	fn game_over_winner_verb_agrees_with_you() {
		let (view, seats) = banner_fixture();
		let text = |winners: &[PlayerId]| {
			let names: Vec<String> = (
				winners
				. iter()
				. map(|id| seat_label_full(&view, &seats, *id))
				. collect()
			);
			format!("{} {} the game!", names.join(" and "), winner_verb(&view, winners))
		};
		assert_eq!(text(&[view.you]), "You win the game!");
		assert_eq!(text(&[1]), format!("{} wins the game!", seats[1].name));
		assert_eq!(text(&[view.you, 1]), format!("You and {} win the game!", seats[1].name));
	}

	#[test]
	fn token_tip_tapping_toggles_switches_and_dismisses() {
		let first = TokenTipTarget { seat: 0, token: ShiftToken::Refund };
		let second = TokenTipTarget { seat: 1, token: ShiftToken::Markdown };
		assert_eq!(toggled_token_tip(None, Some(first)), Some(first));
		assert_eq!(toggled_token_tip(Some(first), Some(first)), None);
		assert_eq!(toggled_token_tip(Some(first), Some(second)), Some(second));
		assert_eq!(toggled_token_tip(Some(second), None), None);
		assert_eq!(toggled_token_tip(None, None), None);
	}
}
