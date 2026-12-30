use crate::ui::Insets;

#[derive(Clone, Copy, Debug, Default)]
pub struct BackGesture {
	pub seq: u64,
	pub phase: u8,
	pub progress: f32,
	pub context: usize,
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QrScanResult {
	Scanned(String),
	Cancelled,
	Error(String),
}

#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct Platform {
	app: android_activity::AndroidApp,
}

#[cfg(not(target_os = "android"))]
#[derive(Clone)]
pub struct Platform;

#[cfg(not(target_os = "android"))]
impl Platform {
	pub fn desktop() -> Platform {
		Platform
	}

	pub fn insets(&self, _window_px: [f32; 2], _ppp: f32) -> Insets {
		Insets::default()
	}

	pub fn show_fatal_error(&self, title: &str, message: &str) {
		eprintln!("{title}: {message}");
	}

	pub fn has_native_clipboard(&self) -> bool {
		false
	}

	pub fn copy_text(&self, _text: &str) {}

	pub fn paste_text(&self) -> Option<String> {
		None
	}

	pub fn has_native_share(&self) -> bool {
		false
	}

	pub fn share_invite_image(&self, _invite: &str, _png: &[u8]) -> bool {
		false
	}

	pub fn has_camera_scanner(&self) -> bool {
		false
	}

	pub fn start_qr_scan(&self) -> bool {
		false
	}

	pub fn take_qr_scan_result(&self) -> Option<QrScanResult> {
		None
	}

	pub fn move_task_to_back(&self) -> bool {
		false
	}

	pub fn configure_back(&self, _context: usize, _enabled: bool) {}

	pub fn back_gesture(&self) -> Option<BackGesture> {
		None
	}
}

#[cfg(target_os = "android")]
fn bridge_class<'local>(
	env: &mut jni::JNIEnv<'local>,
	activity: &jni::objects::JObject<'local>,
) -> Option<jni::objects::JClass<'local>> {
	let loader = (
		env
		. call_method(activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
		. ok()?
		. l()
		. ok()?
	);
	let name = env.new_string("com.kesselsabacc.game.PlatformBridge").ok()?;
	let class = (
		env
		. call_method(
			&loader,
			"loadClass",
			"(Ljava/lang/String;)Ljava/lang/Class;",
			&[jni::objects::JValue::Object(&name)],
		)
		. ok()?
		. l()
		. ok()?
	);
	Some(jni::objects::JClass::from(class))
}

#[cfg(target_os = "android")]
impl Platform {
	pub fn android(app: android_activity::AndroidApp) -> Platform {
		let platform = Platform { app };
		platform.install_insets_listener();
		platform
	}

	fn with_env<R>(&self, f: impl FnOnce(&mut jni::JNIEnv<'_>) -> Option<R>) -> Option<R> {
		let vm = unsafe { jni::JavaVM::from_raw(self.app.vm_as_ptr().cast()) }.ok()?;
		let mut env = vm.attach_current_thread().ok()?;
		f(&mut env)
	}

	fn activity<'local>(&self) -> jni::objects::JObject<'local> {
		unsafe { jni::objects::JObject::from_raw(self.app.activity_as_ptr().cast()) }
	}

	fn install_insets_listener(&self) {
		let _ = self.with_env(|env| {
			let activity = self.activity();
			let class = bridge_class(env, &activity)?;
			let result = env.call_static_method(
				class,
				"installInsetsListener",
				"(Landroid/app/Activity;)V",
				&[jni::objects::JValue::Object(&activity)],
			);
			if result.is_err() {
				let _ = env.exception_clear();
			}
			Some(())
		});
	}

	fn jni_insets(&self) -> Option<[i32; 4]> {
		self.with_env(|env| {
			let activity = self.activity();
			let class = bridge_class(env, &activity)?;
			let value = (
				env
				. call_static_method(class, "windowInsets", "()[I", &[])
				. ok()?
				. l()
				. ok()?
			);
			let array = jni::objects::JIntArray::from(value);
			let mut values = [0i32; 4];
			env.get_int_array_region(&array, 0, &mut values).ok()?;
			Some(values)
		})
	}

	pub fn insets(&self, _window_px: [f32; 2], ppp: f32) -> Insets {
		let Some([left, top, right, bottom]) = self.jni_insets() else {
			return Insets::default();
		};
		let scale = ppp.max(1.0);
		Insets {
			left: left as f32 / scale,
			top: top as f32 / scale,
			right: right as f32 / scale,
			bottom: bottom as f32 / scale,
		}
	}

	pub fn has_native_clipboard(&self) -> bool {
		true
	}

	pub fn copy_text(&self, text: &str) {
		let _ = self.with_env(|env| {
			let activity = self.activity();
			let class = bridge_class(env, &activity)?;
			let text = env.new_string(text).ok()?;
			let result = env.call_static_method(
				class,
				"setClipboard",
				"(Landroid/app/Activity;Ljava/lang/String;)V",
				&[
					jni::objects::JValue::Object(&activity),
					jni::objects::JValue::Object(&text),
				],
			);
			if result.is_err() {
				let _ = env.exception_clear();
			}
			Some(())
		});
	}

	pub fn paste_text(&self) -> Option<String> {
		self.with_env(|env| {
			let activity = self.activity();
			let class = bridge_class(env, &activity)?;
			let value = (
				env
				. call_static_method(
					class,
					"getClipboard",
					"(Landroid/app/Activity;)Ljava/lang/String;",
					&[jni::objects::JValue::Object(&activity)],
				)
				. ok()?
				. l()
				. ok()?
			);
			if value.is_null() {
				return None;
			}
			let text = jni::objects::JString::from(value);
			let text: String = env.get_string(&text).ok()?.into();
			Some(text)
		})
	}

	pub fn has_native_share(&self) -> bool {
		true
	}

	pub fn share_invite_image(&self, invite: &str, png: &[u8]) -> bool {
		let shared = self.with_env(|env| {
			let activity = self.activity();
			let class = bridge_class(env, &activity)?;
			let invite = env.new_string(invite).ok()?;
			let bytes = env.byte_array_from_slice(png).ok()?;
			let bytes = jni::objects::JObject::from(bytes);
			let result = env.call_static_method(
				class,
				"shareInvite",
				"(Landroid/app/Activity;Ljava/lang/String;[B)V",
				&[
					jni::objects::JValue::Object(&activity),
					jni::objects::JValue::Object(&invite),
					jni::objects::JValue::Object(&bytes),
				],
			);
			if result.is_err() {
				let _ = env.exception_clear();
				return None;
			}
			Some(())
		});
		shared.is_some()
	}

	pub fn has_camera_scanner(&self) -> bool {
		true
	}

	pub fn start_qr_scan(&self) -> bool {
		let started = self.with_env(|env| {
			let activity = self.activity();
			let class = bridge_class(env, &activity)?;
			let result = env.call_static_method(
				class,
				"startQrScan",
				"(Landroid/app/Activity;)V",
				&[jni::objects::JValue::Object(&activity)],
			);
			if result.is_err() {
				let _ = env.exception_clear();
				return None;
			}
			Some(())
		});
		started.is_some()
	}

	pub fn take_qr_scan_result(&self) -> Option<QrScanResult> {
		self.with_env(|env| {
			let activity = self.activity();
			let class = bridge_class(env, &activity)?;
			let value = (
				env
				. call_static_method(class, "takeQrScanResult", "()Ljava/lang/String;", &[])
				. ok()?
				. l()
				. ok()?
			);
			if value.is_null() {
				return None;
			}
			let text = jni::objects::JString::from(value);
			let text: String = env.get_string(&text).ok()?.into();
			let (status, payload) = text.split_once('\n').unwrap_or((text.as_str(), ""));
			match status {
				"1" => Some(QrScanResult::Scanned(payload.to_string())),
				"2" => Some(QrScanResult::Cancelled),
				"3" => Some(QrScanResult::Error(payload.to_string())),
				_ => None,
			}
		})
	}

	pub fn move_task_to_back(&self) -> bool {
		let _ = self.with_env(|env| {
			let activity = self.activity();
			let class = bridge_class(env, &activity)?;
			let result = env.call_static_method(
				class,
				"moveTaskToBack",
				"(Landroid/app/Activity;)V",
				&[jni::objects::JValue::Object(&activity)],
			);
			if result.is_err() {
				let _ = env.exception_clear();
			}
			Some(())
		});
		true
	}

	pub fn configure_back(&self, context: usize, enabled: bool) {
		let _ = self.with_env(|env| {
			let activity = self.activity();
			let class = bridge_class(env, &activity)?;
			let result = env.call_static_method(
				class,
				"configureBack",
				"(Landroid/app/Activity;IZ)V",
				&[
					jni::objects::JValue::Object(&activity),
					jni::objects::JValue::Int(context as i32),
					jni::objects::JValue::Bool(u8::from(enabled)),
				],
			);
			if result.is_err() {
				let _ = env.exception_clear();
			}
			Some(())
		});
	}

	pub fn back_gesture(&self) -> Option<BackGesture> {
		self.with_env(|env| {
			let activity = self.activity();
			let class = bridge_class(env, &activity)?;
			let value = (
				env
				. call_static_method(class, "backGestureState", "()Ljava/lang/String;", &[])
				. ok()?
				. l()
				. ok()?
			);
			if value.is_null() {
				return None;
			}
			let text = jni::objects::JString::from(value);
			let text: String = env.get_string(&text).ok()?.into();
			let mut parts = text.split_whitespace();
			let seq: u64 = parts.next()?.parse().ok()?;
			let phase: u8 = parts.next()?.parse().ok()?;
			let progress: f32 = parts.next()?.parse().ok()?;
			let context: usize = parts.next()?.parse().ok()?;
			Some(BackGesture { seq, phase, progress, context })
		})
	}

	pub fn show_fatal_error(&self, title: &str, message: &str) {
		eprintln!("{title}: {message}");
		let _ = self.with_env(|env| {
			let activity = self.activity();
			let class = bridge_class(env, &activity)?;
			let title = env.new_string(title).ok()?;
			let message = env.new_string(message).ok()?;
			let result = env.call_static_method(
				class,
				"showFatalError",
				"(Landroid/app/Activity;Ljava/lang/String;Ljava/lang/String;)V",
				&[
					jni::objects::JValue::Object(&activity),
					jni::objects::JValue::Object(&title),
					jni::objects::JValue::Object(&message),
				],
			);
			if result.is_err() {
				let _ = env.exception_clear();
			}
			Some(())
		});
	}
}
