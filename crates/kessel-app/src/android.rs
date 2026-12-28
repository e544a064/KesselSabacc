use android_activity::AndroidApp;
use winit::event_loop::EventLoop;
use winit::platform::android::EventLoopBuilderExtAndroid;

use crate::app::App;
use crate::platform::Platform;

pub(crate) fn run(android_app: AndroidApp) {
	let platform = Platform::android(android_app.clone());
	let data_dir = android_app.internal_data_path();
	let mut application = App::new(data_dir, platform.clone());
	let event_loop = match EventLoop::builder().with_android_app(android_app).build() {
		Ok(event_loop) => event_loop,
		Err(err) => {
			platform.show_fatal_error("Kessel Sabacc", &format!("Could not start the app: {err}"));
			return;
		}
	};
	if let Err(err) = event_loop.run_app(&mut application) {
		platform.show_fatal_error("Kessel Sabacc", &format!("The app stopped unexpectedly: {err}"));
	}
}
