#![allow(unused_parens)]

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
mod app;
#[cfg(target_os = "android")]
mod art;
#[cfg(target_os = "android")]
mod outline;
#[cfg(target_os = "android")]
mod paths;
#[cfg(target_os = "android")]
mod platform;
#[cfg(target_os = "android")]
mod qr;
#[cfg(target_os = "android")]
mod session;
#[cfg(target_os = "android")]
mod table;
#[cfg(target_os = "android")]
mod ui;

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(android_app: android_activity::AndroidApp) {
	android::run(android_app);
}

#[cfg(not(target_os = "android"))]
pub fn desktop_library_placeholder() {}
