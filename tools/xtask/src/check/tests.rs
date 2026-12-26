use super::Severity;
use super::Violation;
use super::check_source;

fn errors(source: &str) -> Vec<Violation> {
	let violations = check_source("fixture.rs", source);
	violations.into_iter().filter(|violation| violation.severity == Severity::Error).collect()
}

fn rules(source: &str) -> Vec<&'static str> {
	errors(source).into_iter().map(|violation| violation.rule).collect()
}

fn assert_ok(source: &str) {
	let found = errors(source);
	assert!(found.is_empty(), "unexpected style errors: {found:#?}");
}

fn assert_has_rule(source: &str, rule: &str) {
	let found = rules(source);
	assert!(found.contains(&rule), "expected rule {rule}, got {found:?}\nerrors: {:#?}", errors(source));
}

#[test]
fn tabs_only_for_indentation() {
	assert_has_rule("fn main() {\n    let x = 1;\n}\n", "tabs");
	assert_ok("fn main() {\n\tlet x = 1;\n}\n");
}

#[test]
fn width_rule_wraps_breakable_lines_and_exempts_literals_and_comments() {
	let args = (0..40).map(|index| format!("a{index}")).collect::<Vec<_>>().join(", ");
	let long_call = format!("fn main() {{\n\tconsume({args});\n}}\n");
	assert!(long_call.lines().any(|line| line.chars().count() > 110));
	assert_has_rule(&long_call, "line-width");

	let long_literal = format!("fn main() {{\n\tlet text = \"{}\";\n}}\n", "a".repeat(120));
	assert_ok(&long_literal);

	let long_comment = format!("// {}\nfn main() {{}}\n", "a".repeat(150));
	assert_ok(&long_comment);

	let near_limit = format!("fn main() {{\n\tlet value = \"{}\";\n}}\n", "b".repeat(88));
	assert_ok(&near_limit);
}

#[test]
fn imports_must_precede_mod_declarations() {
	assert_has_rule("mod a;\nuse b::C;\n", "imports-before-mod");
	assert_ok("use b::C;\nmod a;\n");
	assert_has_rule("mod outer {\n\tmod inner;\n\tuse x::Y;\n}\n", "imports-before-mod");
	assert_ok("mod outer {\n\tuse x::Y;\n\tmod inner;\n}\n");
}

#[test]
fn multi_line_chains_use_spaced_dots_aligned_under_the_receiver() {
	let good = "fn f() {\n\tlet x = (\n\t\tfoo()\n\t\t. bar()\n\t\t. baz()\n\t);\n\tlet _ = x;\n}\n";
	assert_ok(good);

	let bad_spacing = "fn f() {\n\tfoo()\n\t. bar()\n\t.baz();\n}\n";
	assert_has_rule(bad_spacing, "chain-dot");

	let bad_indent = "fn f() {\n\tfoo()\n\t\t. bar();\n}\n";
	assert_has_rule(bad_indent, "chain-align");
}

#[test]
fn multi_line_chain_initializers_are_parenthesized() {
	let bad = "fn f() {\n\tlet x = foo()\n\t\t. bar();\n\tlet _ = x;\n}\n";
	assert_has_rule(bad, "grouping-parens");
	assert_has_rule(bad, "chain-prefix");
}

#[test]
fn signatures_stay_on_one_line_or_use_block_layout() {
	assert_has_rule("fn f(\n\ta: u8,\n) -> u8 {\n\ta\n}\n", "signature-split");

	let long_one_line = "fn really_long_function_name(aaaaaaaaaaaaaaaaaaaa: u8, bbbbbbbbbbbbbbbbbbbb: u8, cccccccccccccccccccc: u8, dddddddddddddddddddd: u8) {}\n";
	assert_has_rule(long_one_line, "signature-width");

	let wrapped = "fn f(\n\taaaaaaaaaaaaaaaaaa: u8,\n\tbbbbbbbbbbbbbbbbbb: u8,\n\tcccccccccccccccccc: u8,\n\tdddddddddddddddddd: u8,\n\teeeeeeeeeeeeeeeeee: u8,\n) -> u8 {\n\t1\n}\n";
	assert_ok(wrapped);

	// The indentation and trailing ` {` count toward the line width, so a
	// wrapped method whose signature alone is under 110 columns still stays wrapped.
	let indented = "impl X {\n\tfn handle_hello(\n\t\t&mut self,\n\t\tnode: EndpointId,\n\t\tname: String,\n\t\tversion: u16,\n\t\treply: oneshot::Sender<HelloReply>,\n\t) {\n\t}\n}\n";
	assert_ok(indented);

	let missing_comma = "fn f(\n\taaaaaaaaaaaaaaaaaa: u8,\n\tbbbbbbbbbbbbbbbbbb: u8,\n\tcccccccccccccccccc: u8,\n\tdddddddddddddddddd: u8,\n\teeeeeeeeeeeeeeeeee: u8\n) -> u8 {\n\t1\n}\n";
	assert_has_rule(missing_comma, "signature-layout");
}

#[test]
fn multiline_conditions_are_parenthesized() {
	let good = "fn f(alpha: bool, beta: bool) -> u8 {\n\tif (\n\t\talpha\n\t\t&& beta\n\t) {\n\t\t1\n\t} else {\n\t\t0\n\t}\n}\n";
	assert_ok(good);

	let bad = "fn f(alpha: bool, beta: bool) -> u8 {\n\tif alpha\n\t\t&& beta\n\t{\n\t\t1\n\t} else {\n\t\t0\n\t}\n}\n";
	assert_has_rule(bad, "condition-parens");

	let bad_indent = "fn f(alpha: bool, beta: bool) -> u8 {\n\tif (\n\t\talpha\n\t\t\t&& beta\n\t) {\n\t\t1\n\t} else {\n\t\t0\n\t}\n}\n";
	assert_has_rule(bad_indent, "condition-parens");
}

#[test]
fn let_chains_use_the_unparenthesized_layout() {
	let good = "fn f(ready: bool) -> u8 {\n\tif ready\n\t\t&& let Some(value) = Some(1u8)\n\t{\n\t\tvalue\n\t} else {\n\t\t0\n\t}\n}\n";
	assert_ok(good);

	let bad = "fn f(ready: bool) -> u8 {\n\tif (\n\t\tready\n\t\t&& let Some(value) = Some(1u8)\n\t) {\n\t\tvalue\n\t} else {\n\t\t0\n\t}\n}\n";
	assert_has_rule(bad, "let-chain-layout");
}

#[test]
fn let_initializer_expressions_are_parenthesized_when_multiline() {
	let bad = "fn f(a: bool, b: bool) {\n\tlet x = a\n\t\t&& b;\n\tlet _ = x;\n}\n";
	assert_has_rule(bad, "grouping-parens");

	let good = "fn f(a: bool, b: bool) {\n\tlet x = (\n\t\ta\n\t\t&& b\n\t);\n\tlet _ = x;\n}\n";
	assert_ok(good);
}

#[test]
fn attributes_are_one_per_line_and_single_derive() {
	assert_has_rule("#[derive(Clone)] #[derive(Copy)]\nstruct S;\n", "attributes");
	assert_ok("#[derive(Clone, Copy)]\nstruct S;\n");
}

#[test]
fn match_alternatives_align_with_the_first_alternative() {
	let bad = "enum E { A, B, C }\nfn f(e: E) -> u8 {\n\tmatch e {\n\t\tE::A\n\t\t\t| E::B => 1,\n\t\t_ => 0,\n\t}\n}\n";
	assert_has_rule(bad, "match-alternatives");

	let good = "enum E { A, B, C }\nfn f(e: E) -> u8 {\n\tmatch e {\n\t\tE::A\n\t\t| E::B => 1,\n\t\t_ => 0,\n\t}\n}\n";
	assert_ok(good);
}
