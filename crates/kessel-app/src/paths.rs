use std::path::Path;
use std::path::PathBuf;

/// Inputs that decide where the app keeps `identity.key` and `prefs.txt`.
pub struct DataDirInputs<'a> {
	pub cli: Option<PathBuf>,
	pub env: Option<String>,
	pub exe_dir: Option<&'a Path>,
	pub project_dir: Option<PathBuf>,
}

/// Parses `--data-dir <path>` and `--data-dir=<path>`; relative paths resolve against `cwd`.
/// Unrelated arguments are ignored; the last `--data-dir` wins.
#[cfg_attr(target_os = "android", allow(dead_code))]
pub fn parse_data_dir_arg(args: &[String], cwd: &Path) -> Result<Option<PathBuf>, String> {
	let mut iter = args.iter();
	let mut chosen: Option<PathBuf> = None;
	while let Some(arg) = iter.next() {
		let value = if arg == "--data-dir" {
			match iter.next() {
				Some(value) if !value.is_empty() => value.clone(),
				_ => return Err("--data-dir needs a directory path".to_string()),
			}
		} else if let Some(value) = arg.strip_prefix("--data-dir=") {
			if value.is_empty() {
				return Err("--data-dir needs a directory path".to_string());
			}
			value.to_string()
		} else {
			continue;
		};
		let path = PathBuf::from(value);
		chosen = Some(if path.is_absolute() { path } else { cwd.join(path) });
	}
	Ok(chosen)
}

/// Resolution order: `--data-dir`, `KESSEL_DATA_DIR`, `<exe dir>/data` when a `portable`
/// or `portable.txt` file sits next to the executable, then the OS app-data folder.
pub fn resolve_data_dir(inputs: DataDirInputs<'_>, marker_exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
	if let Some(cli) = inputs.cli {
		return Some(cli);
	}
	if let Some(env) = inputs.env {
		if !env.trim().is_empty() {
			return Some(PathBuf::from(env));
		}
	}
	if let Some(exe_dir) = inputs.exe_dir {
		if (
			marker_exists(&exe_dir.join("portable"))
			|| marker_exists(&exe_dir.join("portable.txt"))
		) {
			return Some(exe_dir.join("data"));
		}
	}
	inputs.project_dir
}

/// Gathers the real environment and resolves the data directory for this run.
pub fn default_data_directory(cli_override: Option<PathBuf>) -> Option<PathBuf> {
	let env = std::env::var("KESSEL_DATA_DIR").ok();
	let exe_dir = match std::env::current_exe() {
		Ok(path) => path.parent().map(Path::to_path_buf),
		Err(_) => None,
	};
	let project_dir = match directories::ProjectDirs::from("com", "kesselsabacc", "KesselSabacc") {
		Some(dirs) => Some(dirs.data_dir().to_path_buf()),
		None => None,
	};
	let inputs = DataDirInputs {
		cli: cli_override,
		env,
		exe_dir: exe_dir.as_deref(),
		project_dir,
	};
	resolve_data_dir(inputs, |path| path.is_file())
}

#[cfg(test)]
mod tests;
