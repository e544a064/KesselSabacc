use android_activity::AndroidApp;
use winit::event_loop::EventLoop;
use winit::platform::android::EventLoopBuilderExtAndroid;

use crate::app::App;

pub(crate) fn run(android_app: AndroidApp) {
	let data_dir = android_app.internal_data_path();
	let mut application = App::new(data_dir);
	let event_loop = match EventLoop::builder().with_android_app(android_app).build() {
		Ok(event_loop) => event_loop,
		Err(err) => {
			eprintln!("could not start Android event loop: {err}");
			return;
		}
	};
	if let Err(err) = event_loop.run_app(&mut application) {
		eprintln!("Android event loop failed: {err}");
	}
}
