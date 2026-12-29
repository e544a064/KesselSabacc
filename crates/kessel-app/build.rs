fn main() {
	if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
		return;
	}
	println!("cargo:rerun-if-changed=../../assets/icons/desktop/kessel-sabacc.ico");
	let mut resource = winresource::WindowsResource::new();
	resource.set_icon("../../assets/icons/desktop/kessel-sabacc.ico");
	resource.set("ProductName", "Kessel Sabacc");
	resource.set("FileDescription", "Kessel Sabacc");
	resource.set("OriginalFilename", "kessel-sabacc.exe");
	resource.set("LegalCopyright", "Copyright (C) 2026 Kessel Sabacc contributors");
	resource.set("Comments", "Unofficial non-commercial fan project");
	if let Err(error) = resource.compile() {
		panic!("embed Windows icon resources: {error}");
	}
}
