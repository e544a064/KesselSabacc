fn parse_version_words(version: &str) -> Option<u64> {
	let mut parts = version.trim_start_matches('v').split('.');
	let major: u64 = parts.next()?.parse().ok()?;
	let minor: u64 = parts.next()?.parse().ok()?;
	let patch: u64 = parts.next()?.split('-').next()?.parse().ok()?;
	if major > 0xFFFF || minor > 0xFFFF || patch > 0xFFFF {
		return None;
	}
	Some((major << 48) | (minor << 32) | (patch << 16))
}

fn main() {
	if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
		return;
	}
	println!("cargo:rerun-if-changed=../../assets/icons/desktop/kessel-sabacc.ico");
	println!("cargo:rerun-if-env-changed=KESSEL_RELEASE_VERSION");
	let version = std::env::var("KESSEL_RELEASE_VERSION").unwrap_or_else(|_| {
		std::env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION is set by Cargo")
	});
	let version = version.trim_start_matches('v');
	let mut resource = winresource::WindowsResource::new();
	resource.set_icon("../../assets/icons/desktop/kessel-sabacc.ico");
	resource.set("ProductName", "Kessel Sabacc");
	resource.set("FileDescription", "Kessel Sabacc");
	resource.set("OriginalFilename", "kessel-sabacc.exe");
	resource.set("FileVersion", version);
	resource.set("ProductVersion", version);
	if let Some(words) = parse_version_words(version) {
		resource.set_version_info(winresource::VersionInfo::FILEVERSION, words);
		resource.set_version_info(winresource::VersionInfo::PRODUCTVERSION, words);
	}
	resource.set("LegalCopyright", "Copyright (C) 2026 Kessel Sabacc contributors");
	resource.set("Comments", "Unofficial non-commercial fan project");
	if let Err(error) = resource.compile() {
		panic!("embed Windows icon resources: {error}");
	}
}
