use std::path::Path;
use std::path::PathBuf;

use super::DataDirInputs;
use super::parse_data_dir_arg;
use super::resolve_data_dir;

fn args(values: &[&str]) -> Vec<String> {
	values.iter().map(|value| value.to_string()).collect()
}

fn inputs<'a>(
	cli: Option<&str>,
	env: Option<&str>,
	exe_dir: Option<&'a Path>,
	project: Option<&str>,
) -> DataDirInputs<'a> {
	DataDirInputs {
		cli: cli.map(PathBuf::from),
		env: env.map(str::to_string),
		exe_dir,
		project_dir: project.map(PathBuf::from),
	}
}

#[test]
fn parses_both_data_dir_forms_and_resolves_relative_paths() {
	let cwd = Path::new("work");
	let spaced = parse_data_dir_arg(&args(&["--data-dir", "saves"]), cwd).expect("parses");
	assert_eq!(spaced, Some(PathBuf::from("work").join("saves")));
	let equals = parse_data_dir_arg(&args(&["--data-dir=other/saves"]), cwd).expect("parses");
	assert_eq!(equals, Some(PathBuf::from("work").join("other/saves")));
	let absolute = std::env::temp_dir().join("kessel-absolute");
	let text = absolute.to_string_lossy().to_string();
	let parsed = parse_data_dir_arg(&args(&["--data-dir", &text]), cwd).expect("parses");
	assert_eq!(parsed, Some(absolute));
}

#[test]
fn rejects_missing_or_empty_values_and_ignores_other_args() {
	let cwd = Path::new("work");
	assert!(parse_data_dir_arg(&args(&["--data-dir"]), cwd).is_err());
	assert!(parse_data_dir_arg(&args(&["--data-dir="]), cwd).is_err());
	assert!(parse_data_dir_arg(&args(&["--data-dir", ""]), cwd).is_err());
	let none = parse_data_dir_arg(&args(&["--other", "value"]), cwd).expect("parses");
	assert_eq!(none, None);
	let last = parse_data_dir_arg(
		&args(&["--data-dir", "one", "--data-dir=two"]),
		cwd,
	).expect("parses");
	assert_eq!(last, Some(PathBuf::from("work").join("two")));
}

#[test]
fn precedence_is_cli_then_env_then_portable_then_project() {
	let exe = Path::new("game");
	let marker = |_path: &Path| true;
	let cli = resolve_data_dir(
		inputs(Some("cli"), Some("env"), Some(exe), Some("project")),
		marker,
	);
	assert_eq!(cli, Some(PathBuf::from("cli")));
	let env = resolve_data_dir(
		inputs(None, Some("env"), Some(exe), Some("project")),
		marker,
	);
	assert_eq!(env, Some(PathBuf::from("env")));
	let portable = resolve_data_dir(
		inputs(None, None, Some(exe), Some("project")),
		marker,
	);
	assert_eq!(portable, Some(exe.join("data")));
	let project = resolve_data_dir(
		inputs(None, None, Some(exe), Some("project")),
		|_| false,
	);
	assert_eq!(project, Some(PathBuf::from("project")));
	let fallback = resolve_data_dir(inputs(None, None, None, Some("project")), marker);
	assert_eq!(fallback, Some(PathBuf::from("project")));
	let blank_env = resolve_data_dir(
		inputs(None, Some("   "), Some(exe), Some("project")),
		marker,
	);
	assert_eq!(blank_env, Some(exe.join("data")));
}

#[test]
fn either_portable_marker_selects_data_beside_the_executable() {
	let exe = Path::new("game");
	let plain = |path: &Path| path == exe.join("portable");
	let with_plain = resolve_data_dir(
		inputs(None, None, Some(exe), Some("project")),
		plain,
	);
	assert_eq!(with_plain, Some(exe.join("data")));
	let text = |path: &Path| path == exe.join("portable.txt");
	let with_text = resolve_data_dir(
		inputs(None, None, Some(exe), Some("project")),
		text,
	);
	assert_eq!(with_text, Some(exe.join("data")));
}
