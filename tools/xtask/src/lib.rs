#![allow(unused_parens)]

pub use check::check_source;
pub use check::check_workspace;
pub use check::Severity;
pub use check::Violation;

pub mod check;
pub mod icons;
pub mod lexer;
