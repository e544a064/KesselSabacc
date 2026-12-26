use std::path::Path;
use std::path::PathBuf;

use proc_macro2::TokenStream;
use proc_macro2::TokenTree;
use syn::Attribute;
use syn::Expr;
use syn::ExprBinary;
use syn::ExprIf;
use syn::ExprParen;
use syn::ExprWhile;
use syn::Item;
use syn::ItemFn;
use syn::ItemMod;
use syn::Local;
use syn::PatOr;
use syn::ReturnType;
use syn::Signature;
use syn::visit::Visit;
use syn::spanned::Spanned;
use unicode_width::UnicodeWidthChar;
use walkdir::WalkDir;

use crate::lexer::LineInfo;
use crate::lexer::classify_lines;
use crate::lexer::line_width;

const MAX_WIDTH: usize = 110;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
	Error,
	Warning,
}

impl Severity {
	pub fn label(self) -> &'static str {
		match self {
			Severity::Error => "error",
			Severity::Warning => "warning",
		}
	}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
	pub file: String,
	pub line: usize,
	pub column: usize,
	pub severity: Severity,
	pub rule: &'static str,
	pub message: String,
}

impl Violation {
	fn new(
		file: impl Into<String>,
		line: usize,
		column: usize,
		severity: Severity,
		rule: &'static str,
		message: impl Into<String>,
	) -> Violation {
		Violation {
			file: file.into(),
			line,
			column,
			severity,
			rule,
			message: message.into(),
		}
	}
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenKind {
	Literal,
	Ident,
	Other,
}

struct TokenInfo {
	kind: TokenKind,
	width: usize,
	start_line: usize,
	end_line: usize,
}

struct Ctx<'a> {
	file: &'a str,
	lines: Vec<&'a str>,
	line_info: Vec<LineInfo>,
	tokens: Vec<TokenInfo>,
	violations: Vec<Violation>,
}

impl<'a> Ctx<'a> {
	fn text(&self, line: usize) -> &'a str {
		self.lines.get(line.saturating_sub(1)).copied().unwrap_or("")
	}

	fn trimmed(&self, line: usize) -> &'a str {
		self.text(line).trim()
	}

	fn indent_tabs(&self, line: usize) -> usize {
		self.text(line).chars().take_while(|ch| *ch == '\t').count()
	}

	fn info(&self, line: usize) -> Option<&LineInfo> {
		self.line_info.get(line.saturating_sub(1))
	}

	fn push(
		&mut self,
		line: usize,
		column: usize,
		severity: Severity,
		rule: &'static str,
		message: impl Into<String>,
	) {
		self.violations.push(Violation::new(self.file, line, column, severity, rule, message));
	}

	fn error(&mut self, line: usize, column: usize, rule: &'static str, message: impl Into<String>) {
		self.push(line, column, Severity::Error, rule, message);
	}

	fn token_exempts_width(&self, line: usize) -> bool {
		let indent_cols = self.indent_tabs(line) * 4;
		for token in &self.tokens {
			if token.start_line > line || token.end_line < line {
				continue;
			}
			if token.kind == TokenKind::Literal && token.end_line > token.start_line {
				return true;
			}
			let indivisible = token.kind == TokenKind::Literal || token.kind == TokenKind::Ident;
			if indivisible && token.width + indent_cols + 4 > MAX_WIDTH {
				return true;
			}
		}
		false
	}

	fn line_checks(&mut self) {
		for index in 0..self.lines.len() {
			let number = index + 1;
			let info = self.line_info.get(index).cloned().unwrap_or_default();
			if info.starts_in_noncode {
				continue;
			}
			let text = self.lines[index];
			let content = text.trim_start_matches([' ', '\t']);
			if !content.is_empty() {
				let leading: String = (
					text
					. chars()
					. take_while(|ch| *ch == ' ' || *ch == '\t')
					. collect()
				);
				if leading.contains(' ') {
					self.error(number, 1, "tabs", "leading indentation must use tabs, never spaces");
				}
			}
			if info.comment_only() {
				continue;
			}
			let trimmed = text.trim_start_matches('\t');
			if trimmed.starts_with('.') && !trimmed.starts_with("..") && !trimmed.starts_with(". ") {
				let column = self.indent_tabs(number) + 1;
				self.error(
					number,
					column,
					"chain-dot",
					"put one space after the leading dot: '. method()' or '. field'",
				);
			}
			let width = info.code_width();
			if width > MAX_WIDTH && !self.token_exempts_width(number) {
				let column = overflow_column(text, info.trailing_comment_col);
				self.error(
					number,
					column,
					"line-width",
					format!(
						"line is {width} columns wide; wrap it manually to at most {MAX_WIDTH} columns (only indivisible literals/tokens may overflow)"
					),
				);
			}
		}
	}
}

fn overflow_column(line: &str, comment_col: Option<usize>) -> usize {
	let mut width = 0usize;
	let mut column = 1usize;
	for ch in line.chars() {
		if let Some(limit) = comment_col {
			if width >= limit {
				break;
			}
		}
		width += if ch == '\t' {
			4
		} else {
			UnicodeWidthChar::width(ch).unwrap_or(0)
		};
		if width > MAX_WIDTH {
			return column;
		}
		column += 1;
	}
	column
}

fn flatten_tokens(stream: TokenStream, out: &mut Vec<TokenInfo>) {
	for tree in stream {
		match tree {
			TokenTree::Group(group) => flatten_tokens(group.stream(), out),
			TokenTree::Literal(literal) => {
				let span = literal.span();
				out.push(TokenInfo {
					kind: TokenKind::Literal,
					width: line_width(&literal.to_string()),
					start_line: span.start().line,
					end_line: span.end().line,
				});
			}
			TokenTree::Ident(ident) => {
				let span = ident.span();
				out.push(TokenInfo {
					kind: TokenKind::Ident,
					width: line_width(&ident.to_string()),
					start_line: span.start().line,
					end_line: span.end().line,
				});
			}
			TokenTree::Punct(punct) => {
				let span = punct.span();
				out.push(TokenInfo {
					kind: TokenKind::Other,
					width: 1,
					start_line: span.start().line,
					end_line: span.end().line,
				});
			}
		}
	}
}

struct StyleVisitor<'c, 's> {
	ctx: &'c mut Ctx<'s>,
}

impl<'c, 's> StyleVisitor<'c, 's> {
	fn check_attrs(&mut self, attrs: &[Attribute]) {
		let mut previous: Option<usize> = None;
		let mut derives = 0usize;
		for attr in attrs {
			let line = attr.pound_token.span.start().line;
			if previous == Some(line) {
				self.ctx.error(line, 1, "attributes", "put each attribute on its own line");
			}
			previous = Some(line);
			if attr.path().is_ident("derive") {
				derives += 1;
				if derives > 1 {
					self.ctx.error(line, 1, "attributes", "use a single #[derive(...)] attribute per item");
				}
			}
		}
	}

	fn check_module_scope(&mut self, items: &[Item]) {
		let mut first_mod: Option<usize> = None;
		for item in items {
			match item {
				Item::Mod(module) => {
					if first_mod.is_none() {
						first_mod = Some(module.mod_token.span.start().line);
					}
				}
				Item::Use(import) => {
					if let Some(mod_line) = first_mod {
						let line = import.use_token.span.start().line;
						self.ctx.error(
							line,
							1,
							"imports-before-mod",
							format!("move this use above the first mod declaration (line {mod_line})"),
						);
					}
				}
				_ => {}
			}
		}
	}

	fn check_signature(&mut self, sig: &Signature) {
		let start_line = sig.fn_token.span.start().line;
		if sig.generics.lt_token.is_some() && sig.generics.gt_token.is_some() {
			let generic_end = sig.generics.gt_token.as_ref().map(|t| t.span.end().line).unwrap_or(start_line);
			if generic_end > start_line {
				self.ctx.error(
					start_line,
					1,
					"signature-layout",
					"keep generic parameters on the signature's first line",
				);
			}
		}
		let close_line = sig.paren_token.span.close().start().line;
		let output_line = match &sig.output {
			ReturnType::Default => close_line,
			ReturnType::Type(_, ty) => ty.span().end().line.max(close_line),
		};
		let where_line = match &sig.generics.where_clause {
			Some(clause) => clause.span().end().line,
			None => output_line,
		};
		let last_line = output_line.max(where_line);
		let base = self.ctx.indent_tabs(start_line);
		if start_line == last_line {
			let line = self.ctx.text(start_line).trim();
			let before_body = line.split(" {").next().unwrap_or(line);
			let width = line_width(before_body.trim_end());
			if width > MAX_WIDTH {
				self.ctx.error(
					start_line,
					1,
					"signature-width",
					format!(
						"function signature is {width} columns; wrap it with one parameter per line, a trailing comma, and ')' plus the return type on their own line"
					),
				);
			}
			return;
		}
		let single_width = self.signature_single_line_width(start_line, last_line);
		let full_single_width = base * 4 + single_width + 2;
		if full_single_width <= MAX_WIDTH {
			self.ctx.error(
				start_line,
				1,
				"signature-split",
				format!("signature fits in {full_single_width} columns; keep it on one line"),
			);
			return;
		}
		if !self.ctx.text(start_line).trim_end().ends_with('(') {
			self.ctx.error(
				start_line,
				1,
				"signature-layout",
				"wrapped signature: end the first line with '('",
			);
		}
		let mut parameter_lines: Vec<usize> = Vec::new();
		for arg in &sig.inputs {
			let span = arg.span();
			let first = span.start().line;
			let last = span.end().line;
			parameter_lines.push(first);
			if first <= start_line {
				self.ctx.error(
					first,
					1,
					"signature-layout",
					"wrapped signature: put each parameter on its own line",
				);
			}
			if self.ctx.indent_tabs(first) != base + 1 {
				self.ctx.error(
					first,
					1,
					"signature-layout",
					"wrapped signature: indent parameters one tab deeper than 'fn'",
				);
			}
			if !self.ctx.text(last).trim_end().ends_with(',') {
				self.ctx.error(
					last,
					1,
					"signature-layout",
					"wrapped signature: end every parameter line with a comma",
				);
			}
		}
		if self.ctx.indent_tabs(close_line) != base || !self.ctx.trimmed(close_line).starts_with(')') {
			self.ctx.error(
				close_line,
				1,
				"signature-layout",
				"wrapped signature: put ')' on its own line aligned with 'fn'",
			);
		}
		if !matches!(sig.output, ReturnType::Default) && output_line != close_line {
			self.ctx.error(
				close_line,
				1,
				"signature-layout",
				"wrapped signature: put the return type on the closing ')' line",
			);
		}
		if where_line != output_line && where_line != close_line {
			self.ctx.error(
				where_line,
				1,
				"signature-layout",
				"wrapped signature: keep a where clause on the closing ')' line or review its block layout",
			);
		}
	}

	fn signature_single_line_width(&self, start_line: usize, end_line: usize) -> usize {
		let mut parts: Vec<&str> = Vec::new();
		for line in start_line..=end_line {
			parts.push(self.ctx.trimmed(line));
		}
		let joined = parts.join(" ");
		let collapsed = joined.split_whitespace().collect::<Vec<_>>().join(" ");
		let without_body = collapsed.trim_end_matches('{').trim_end();
		let normalized = (
			without_body
			. replace(", )", ")")
			. replace(",)", ")")
			. replace("( ", "(")
			. replace(" )", ")")
		);
		line_width(&normalized)
	}

	/// Checks the layout of a chain whose steps are broken across lines.
	fn check_chain(&mut self, expr: &Expr) {
		let (steps, base) = collect_chain(expr);
		if !chain_is_broken(&steps) {
			return;
		}
		let base_start = base.span().start();
		let base_line = base_start.line;
		let line_text = self.ctx.text(base_line);
		let prefix: String = line_text.chars().take(base_start.column).collect();
		if !prefix.trim().is_empty() {
			self.ctx.error(
				base_line,
				base_start.column + 1,
				"chain-prefix",
				"start a multi-line chain on its own line (or put the parenthesized chain on the next line after '(')",
			);
			return;
		}
		let depth = self.ctx.indent_tabs(base_line);
		for step in &steps {
			if step.dot_line <= step.receiver_end_line {
				self.ctx.error(
					step.dot_line.max(1),
					1,
					"chain-lines",
					format!(
						"put '. {}' on its own line aligned with the receiver",
						step.name
					),
				);
				continue;
			}
			if self.ctx.indent_tabs(step.dot_line) != depth {
				self.ctx.error(
					step.dot_line,
					1,
					"chain-align",
					format!(
						"align '. {}' with the receiver: {} tab(s), found {}",
						step.name,
						depth,
						self.ctx.indent_tabs(step.dot_line)
					),
				);
			}
			let trimmed = self.ctx.trimmed(step.dot_line);
			if !trimmed.starts_with('.') || trimmed.starts_with("..") {
				self.ctx.error(
					step.dot_line,
					1,
					"chain-lines",
					format!("start the '. {}' continuation line with '.'", step.name),
				);
				continue;
			}
			let after_dot = trimmed[1..].trim_start();
			let matched = match after_dot.strip_prefix(step.name.as_str()) {
				Some(rest) => match rest.chars().next() {
					Some(next) => !(next.is_alphanumeric() || next == '_'),
					None => true,
				},
				None => false,
			};
			if !matched {
				self.ctx.error(
					step.dot_line,
					1,
					"chain-order",
					format!("expected '. {}' here, found '{}'", step.name, trimmed),
				);
			}
		}
	}

	fn visit_chain_children(&mut self, expr: &Expr) {
		let mut cur = expr;
		loop {
			match cur {
				Expr::MethodCall(call) => {
					for arg in &call.args {
						self.visit_expr(arg);
					}
					cur = &call.receiver;
				}
				Expr::Field(field) => cur = &field.base,
				Expr::Await(await_expr) => cur = &await_expr.base,
				Expr::Try(try_expr) => cur = &try_expr.expr,
				other => {
					self.visit_expr(other);
					break;
				}
			}
		}
	}

	fn check_let_parentheses(&mut self, let_line: usize, paren: &ExprParen, what: &str) {
		let open_line = paren.paren_token.span.open().start().line;
		let close_line = paren.paren_token.span.close().start().line;
		let base = self.ctx.indent_tabs(let_line);
		if open_line != let_line || !self.ctx.text(let_line).trim_end().ends_with('(') {
			self.ctx.error(
				let_line,
				1,
				"grouping-parens",
				format!("open the parenthesized {what} on the 'let' line: end that line with '= ('"),
			);
		}
		if self.ctx.indent_tabs(close_line) != base || !self.ctx.trimmed(close_line).starts_with(')') {
			self.ctx.error(
				close_line,
				1,
				"grouping-parens",
				"put the closing ')' on its own line aligned with 'let'",
			);
		}
		if paren.expr.span().start().line <= let_line {
			self.ctx.error(
				let_line,
				1,
				"grouping-parens",
				format!("start the {what} on the line after '(' at one extra tab"),
			);
		}
	}

	fn check_condition(&mut self, kind: &'static str, start_line: usize, cond: &Expr, brace_line: usize) {
		let cond_start = cond.span().start().line;
		let cond_end = cond.span().end().line;
		let multi = cond_start != cond_end || start_line != cond_start || brace_line != cond_end;
		if !multi {
			return;
		}
		let base = self.ctx.indent_tabs(start_line);
		if contains_let(cond) {
			let open = format!("{kind} (");
			if self.ctx.trimmed(start_line).ends_with(&open) {
				self.ctx.error(
					start_line,
					1,
					"let-chain-layout",
					"do not parenthesize a let chain; indent '&&' continuations one tab in, with '{' on its own line",
				);
			}
			for line in cond_start + 1..=cond_end {
				let trimmed = self.ctx.trimmed(line);
				if (
					(trimmed.starts_with("&&") || trimmed.starts_with("||"))
					&& self.ctx.indent_tabs(line) != base + 1
				) {
					self.ctx.error(
						line,
						1,
						"let-chain-layout",
						"indent '&&' / '||' let-chain continuations one tab deeper than if/while",
					);
				}
			}
			if (
				brace_line <= cond_end
				|| self.ctx.indent_tabs(brace_line) != base
				|| !self.ctx.trimmed(brace_line).starts_with('{')
			) {
				self.ctx.error(
					brace_line.max(cond_end),
					1,
					"let-chain-layout",
					"put '{' on its own line aligned with if/while after a multi-line let chain",
				);
			}
			return;
		}
		let expected_open = format!("{kind} (");
		if !self.ctx.trimmed(start_line).ends_with(&expected_open) {
			self.ctx.error(
				start_line,
				1,
				"condition-parens",
				format!("wrap a multi-line {kind} condition in parentheses so this line ends with '{expected_open}'"),
			);
			return;
		}
		if (
			brace_line != cond_end
			|| self.ctx.indent_tabs(brace_line) != base
			|| !self.ctx.trimmed(brace_line).starts_with(") {")
		) {
			self.ctx.error(
				brace_line.max(cond_end),
				1,
				"condition-parens",
				"close a parenthesized condition with ') {' on its own line aligned with if/while",
			);
		}
		for line in start_line + 1..brace_line {
			let trimmed = self.ctx.trimmed(line);
			if trimmed.is_empty() || self.ctx.info(line).map(|i| i.comment_only()).unwrap_or(false) {
				continue;
			}
			let indent = self.ctx.indent_tabs(line);
			if (trimmed.starts_with("&&") || trimmed.starts_with("||")) && indent != base + 1 {
				self.ctx.error(
					line,
					1,
					"condition-parens",
					"indent condition lines (including '&&' / '||') one tab deeper than if/while",
				);
			} else if indent < base + 1 {
				self.ctx.error(
					line,
					1,
					"condition-parens",
					"indent all parenthesized condition lines one tab deeper than if/while",
				);
			}
		}
	}
}

impl<'c, 's, 'a> Visit<'a> for StyleVisitor<'c, 's> {
	fn visit_file(&mut self, file: &'a syn::File) {
		self.check_attrs(&file.attrs);
		self.check_module_scope(&file.items);
		syn::visit::visit_file(self, file);
	}

	fn visit_item(&mut self, item: &'a Item) {
		self.check_attrs(item_attrs(item));
		syn::visit::visit_item(self, item);
	}

	fn visit_item_mod(&mut self, item: &'a ItemMod) {
		if let Some((_, items)) = &item.content {
			self.check_module_scope(items);
		}
		syn::visit::visit_item_mod(self, item);
	}

	fn visit_field(&mut self, field: &'a syn::Field) {
		self.check_attrs(&field.attrs);
		syn::visit::visit_field(self, field);
	}

	fn visit_variant(&mut self, variant: &'a syn::Variant) {
		self.check_attrs(&variant.attrs);
		syn::visit::visit_variant(self, variant);
	}

	fn visit_arm(&mut self, arm: &'a syn::Arm) {
		self.check_attrs(&arm.attrs);
		syn::visit::visit_arm(self, arm);
	}

	fn visit_item_fn(&mut self, item: &'a ItemFn) {
		self.check_signature(&item.sig);
		syn::visit::visit_item_fn(self, item);
	}

	fn visit_impl_item_fn(&mut self, item: &'a syn::ImplItemFn) {
		self.check_signature(&item.sig);
		syn::visit::visit_impl_item_fn(self, item);
	}

	fn visit_trait_item_fn(&mut self, item: &'a syn::TraitItemFn) {
		self.check_signature(&item.sig);
		syn::visit::visit_trait_item_fn(self, item);
	}

	fn visit_expr(&mut self, expr: &'a Expr) {
		if is_chain_node(expr) {
			self.check_chain(expr);
			self.visit_chain_children(expr);
		} else {
			syn::visit::visit_expr(self, expr);
		}
	}

	fn visit_local(&mut self, local: &'a Local) {
		let let_line = local.let_token.span.start().line;
		if let Some(init) = &local.init {
			let expr: &Expr = init.expr.as_ref();
			let start_line = expr.span().start().line;
			let end_line = expr.span().end().line;
			if end_line > start_line {
				match expr {
					Expr::Paren(paren) => {
						let inner = &*paren.expr;
						if is_chain_node(inner) {
							let (steps, _) = collect_chain(inner);
							if chain_is_broken(&steps) {
								self.check_let_parentheses(let_line, paren, "chain");
							}
						} else if matches!(inner, Expr::Binary(_)) {
							self.check_let_parentheses(let_line, paren, "expression");
						}
					}
					Expr::Binary(_) => {
						self.ctx.error(
							start_line,
							1,
							"grouping-parens",
							"wrap this multi-line expression in parentheses after '=': let x = ( ... );",
						);
					}
					_ => {
						if is_chain_node(expr) {
							let (steps, _) = collect_chain(expr);
							if chain_is_broken(&steps) {
								self.ctx.error(
									start_line,
									1,
									"grouping-parens",
									"wrap this multi-line chain initializer in parentheses after '=': let x = ( ... );",
								);
							}
						}
					}
				}
			}
		}
		syn::visit::visit_local(self, local);
	}

	fn visit_expr_if(&mut self, expr: &'a ExprIf) {
		let start_line = expr.if_token.span.start().line;
		let brace_line = expr.then_branch.brace_token.span.open().start().line;
		self.check_condition("if", start_line, &expr.cond, brace_line);
		syn::visit::visit_expr_if(self, expr);
	}

	fn visit_expr_while(&mut self, expr: &'a ExprWhile) {
		let start_line = expr.while_token.span.start().line;
		let brace_line = expr.body.brace_token.span.open().start().line;
		self.check_condition("while", start_line, &expr.cond, brace_line);
		syn::visit::visit_expr_while(self, expr);
	}

	fn visit_expr_binary(&mut self, expr: &'a ExprBinary) {
		let start = expr.span().start().line;
		let end = expr.span().end().line;
		if end > start {
			let base = self.ctx.indent_tabs(start);
			let first = self.ctx.trimmed(start);
			let let_chain_condition = (
				first.starts_with("if ")
				|| first.starts_with("} else if ")
				|| first.starts_with("while ")
			);
			if !let_chain_condition {
				for line in start + 1..=end {
					let trimmed = self.ctx.trimmed(line);
					if (
						(trimmed.starts_with("&&") || trimmed.starts_with("||"))
						&& self.ctx.indent_tabs(line) != base
					) {
						self.ctx.error(
							line,
							1,
							"operator-align",
							"continuation '&&' / '||' must align with the first operand of the expression",
						);
					}
				}
			}
		}
		syn::visit::visit_expr_binary(self, expr);
	}

	fn visit_pat_or(&mut self, pat: &'a PatOr) {
		let start = pat.span().start().line;
		let end = pat.span().end().line;
		if end > start {
			let base = self.ctx.indent_tabs(start);
			for line in start + 1..=end {
				let trimmed = self.ctx.trimmed(line);
				if trimmed.starts_with('|') && self.ctx.indent_tabs(line) != base {
					self.ctx.error(
						line,
						1,
						"match-alternatives",
						"line-leading '|' must align with the first alternative",
					);
				}
			}
		}
		syn::visit::visit_pat_or(self, pat);
	}
}

fn item_attrs(item: &Item) -> &[Attribute] {
	match item {
		Item::Const(item) => &item.attrs,
		Item::Enum(item) => &item.attrs,
		Item::ExternCrate(item) => &item.attrs,
		Item::Fn(item) => &item.attrs,
		Item::ForeignMod(item) => &item.attrs,
		Item::Impl(item) => &item.attrs,
		Item::Macro(item) => &item.attrs,
		Item::Mod(item) => &item.attrs,
		Item::Static(item) => &item.attrs,
		Item::Struct(item) => &item.attrs,
		Item::Trait(item) => &item.attrs,
		Item::TraitAlias(item) => &item.attrs,
		Item::Type(item) => &item.attrs,
		Item::Union(item) => &item.attrs,
		Item::Use(item) => &item.attrs,
		_ => &[],
	}
}

fn is_chain_node(expr: &Expr) -> bool {
	matches!(
		expr,
		Expr::MethodCall(_) | Expr::Field(_) | Expr::Await(_) | Expr::Try(_)
	)
}

fn member_name(member: &syn::Member) -> String {
	match member {
		syn::Member::Named(ident) => ident.to_string(),
		syn::Member::Unnamed(index) => index.index.to_string(),
	}
}

struct ChainStep {
	name: String,
	dot_line: usize,
	receiver_end_line: usize,
}

fn chain_is_broken(steps: &[ChainStep]) -> bool {
	steps.iter().any(|step| step.dot_line > step.receiver_end_line)
}

fn collect_chain(expr: &Expr) -> (Vec<ChainStep>, &Expr) {
	let mut steps: Vec<ChainStep> = Vec::new();
	let mut cur = expr;
	let base = loop {
		match cur {
			Expr::MethodCall(call) => {
				steps.push(ChainStep {
					name: call.method.to_string(),
					dot_line: call.method.span().start().line,
					receiver_end_line: call.receiver.span().end().line,
				});
				cur = &call.receiver;
			}
			Expr::Field(field) => {
				steps.push(ChainStep {
					name: member_name(&field.member),
					dot_line: field.member.span().start().line,
					receiver_end_line: field.base.span().end().line,
				});
				cur = &field.base;
			}
			Expr::Await(await_expr) => {
				steps.push(ChainStep {
					name: "await".to_string(),
					dot_line: await_expr.await_token.span.start().line,
					receiver_end_line: await_expr.base.span().end().line,
				});
				cur = &await_expr.base;
			}
			Expr::Try(try_expr) => cur = &try_expr.expr,
			other => break other,
		}
	};
	steps.reverse();
	(steps, base)
}

struct LetFinder {
	found: bool,
}

impl<'ast> Visit<'ast> for LetFinder {
	fn visit_expr_let(&mut self, _: &'ast syn::ExprLet) {
		self.found = true;
	}
}

fn contains_let(expr: &Expr) -> bool {
	let mut finder = LetFinder { found: false };
	finder.visit_expr(expr);
	finder.found
}

fn sort_violations(violations: &mut [Violation]) {
	violations.sort_by(|a, b| {
		(a.file.as_str(), a.line, a.column, a.rule).cmp(&(b.file.as_str(), b.line, b.column, b.rule))
	});
}

/// Checks one Rust source file in memory (used by the workspace scan and the fixture tests).
pub fn check_source(file: &str, source: &str) -> Vec<Violation> {
	let lines: Vec<&str> = source.lines().collect();
	let line_info = classify_lines(source);
	let mut tokens: Vec<TokenInfo> = Vec::new();
	if let Ok(stream) = source.parse::<TokenStream>() {
		flatten_tokens(stream, &mut tokens);
	}
	let mut ctx = Ctx { file, lines, line_info, tokens, violations: Vec::new() };
	ctx.line_checks();
	match syn::parse_file(source) {
		Ok(parsed) => {
			let mut visitor = StyleVisitor { ctx: &mut ctx };
			visitor.visit_file(&parsed);
		}
		Err(error) => {
			let start = error.span().start();
			ctx.error(
				start.line.max(1),
				start.column + 1,
				"parse",
				format!("could not parse Rust source: {error}"),
			);
		}
	}
	sort_violations(&mut ctx.violations);
	ctx.violations
}

fn relative_path(path: &Path, root: &Path) -> String {
	path
	. strip_prefix(root)
	. unwrap_or(path)
	. to_string_lossy()
	. replace('\\', "/")
}

/// Scans every `.rs` and `Cargo.toml` under `root`, skipping `target` and `.git`.
pub fn check_workspace(root: &Path) -> Vec<Violation> {
	let mut violations: Vec<Violation> = Vec::new();
	let root_manifest = root.join("Cargo.toml");
	if root_manifest.is_file() {
		check_manifest(&root_manifest, root, true, &mut violations);
	}
	let walker = WalkDir::new(root).into_iter().filter_entry(|entry| {
		let name = entry.file_name().to_string_lossy();
		name != "target" && name != ".git"
	});
	for entry in walker.flatten() {
		let path = entry.path();
		if !path.is_file() {
			continue;
		}
		let relative = relative_path(path, root);
		if entry.file_name() == "Cargo.toml" {
			if path != root_manifest {
				check_manifest(path, root, false, &mut violations);
			}
		} else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
			match std::fs::read_to_string(path) {
				Ok(source) => violations.extend(check_source(&relative, &source)),
				Err(error) => violations.push(Violation::new(
					relative,
					1,
					1,
					Severity::Error,
					"io",
					format!("could not read source: {error}"),
				)),
			}
		}
	}
	sort_violations(&mut violations);
	violations
}

fn check_manifest(path: &Path, workspace_root: &Path, is_workspace: bool, out: &mut Vec<Violation>) {
	let relative = relative_path(path, workspace_root);
	let source = match std::fs::read_to_string(path) {
		Ok(source) => source,
		Err(error) => {
			out.push(Violation::new(
				relative,
				1,
				1,
				Severity::Error,
				"io",
				format!("could not read manifest: {error}"),
			));
			return;
		}
	};
	for (index, line) in source.lines().enumerate() {
		let leading: String = line.chars().take_while(|ch| *ch == ' ' || *ch == '\t').collect();
		if leading.contains(' ') {
			out.push(Violation::new(
				relative.clone(),
				index + 1,
				1,
				Severity::Error,
				"tabs",
				"Cargo.toml indentation must use tabs, never spaces",
			));
		}
	}
	let value: toml::Value = match toml::from_str(&source) {
		Ok(value) => value,
		Err(error) => {
			out.push(Violation::new(
				relative,
				1,
				1,
				Severity::Error,
				"parse",
				format!("could not parse Cargo.toml: {error}"),
			));
			return;
		}
	};
	let allow_path: &[&str] = if is_workspace {
		&["workspace", "lints", "rust", "unused_parens"]
	} else {
		&["lints", "rust", "unused_parens"]
	};
	let mut allow = value.get(allow_path[0]);
	for segment in &allow_path[1..] {
		allow = allow.and_then(|current| current.get(segment));
	}
	if allow.and_then(|item| item.as_str()) != Some("allow") {
		let table = if is_workspace { "[workspace.lints.rust]" } else { "[lints.rust]" };
		out.push(Violation::new(
			relative.clone(),
			1,
			1,
			Severity::Error,
			"lints",
			format!(
				"add '{table}' with 'unused_parens = \"allow\"' (workspace and every crate manifest must allow it)"
			),
		));
	}
	if is_workspace {
		return;
	}
	let Some(manifest_dir) = path.parent() else {
		return;
	};
	let mut roots: Vec<PathBuf> = Vec::new();
	if let Some(path) = value.get("lib").and_then(|lib| lib.get("path")).and_then(|item| item.as_str()) {
		roots.push(manifest_dir.join(path));
	}
	if let Some(bins) = value.get("bin").and_then(|bins| bins.as_array()) {
		for bin in bins {
			if let Some(path) = bin.get("path").and_then(|item| item.as_str()) {
				roots.push(manifest_dir.join(path));
			}
		}
	}
	for default in ["src/lib.rs", "src/main.rs"] {
		let candidate = manifest_dir.join(default);
		if candidate.is_file() {
			roots.push(candidate);
		}
	}
	roots.sort();
	roots.dedup();
	for root in roots {
		let root_relative = relative_path(&root, workspace_root);
		match std::fs::read_to_string(&root) {
			Ok(text) => {
				if !text.contains("#![allow(unused_parens)]") {
					out.push(Violation::new(
						root_relative,
						1,
						1,
						Severity::Error,
						"lints",
						"crate root must include '#![allow(unused_parens)]'",
					));
				}
			}
			Err(error) => out.push(Violation::new(
				root_relative,
				1,
				1,
				Severity::Error,
				"io",
				format!("could not read crate root: {error}"),
			)),
		}
	}
}

#[cfg(test)]
mod tests;
