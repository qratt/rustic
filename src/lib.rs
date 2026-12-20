/*!
rustic

Application based on the [Abscissa] framework.

[Abscissa]: https://github.com/iqlusioninc/abscissa
*/

#![warn(
    // unreachable_pub, // frequently check
    // TODO: Activate and create better docs
    // missing_docs,
    rust_2018_idioms,
    trivial_casts,
    unused_lifetimes,
    unused_qualifications,
    // TODO: Activate if you're feeling like fixing stuff 
    // clippy::pedantic,
    // clippy::correctness,
    // clippy::suspicious,
    // clippy::complexity,
    // clippy::perf,
    clippy::nursery,
    bad_style,
    dead_code,
    improper_ctypes,
    missing_copy_implementations,
    missing_debug_implementations,
    non_shorthand_field_patterns,
    overflowing_literals,
    path_statements,
    patterns_in_fns_without_body,
    trivial_numeric_casts,
    unused_results,
    unused_extern_crates,
    unused_import_braces,
    unconditional_recursion,
    unused,
    unused_allocation,
    unused_comparisons,
    unused_parens,
    while_true,
    clippy::cast_lossless,
    clippy::default_trait_access,
    clippy::doc_markdown,
    clippy::manual_string_new,
    clippy::match_same_arms,
    clippy::semicolon_if_nothing_returned,
    clippy::trivially_copy_pass_by_ref
)]
#![allow(
    // Popped up in 1.83.0
    non_local_definitions,
    // False-positive in WebDavFs
    mismatched_lifetime_syntaxes,
    clippy::module_name_repetitions,
    clippy::redundant_pub_crate,
    clippy::missing_const_for_fn
)]

pub mod application;
pub(crate) mod commands;
pub(crate) mod config;
pub(crate) mod error;
pub(crate) mod filtering;
pub(crate) mod helpers;
pub(crate) mod jinja;
#[cfg(any(feature = "prometheus", feature = "opentelemetry"))]
pub(crate) mod metrics;
pub(crate) mod repository;

// rustic_cli Public API

/// Abscissa core prelude
pub use abscissa_core::prelude::*;

/// Application state
pub use crate::application::RUSTIC_APP;

/// Rustic config
pub use crate::config::RusticConfig;

/// Completions
pub use crate::commands::completions::generate_completion;

/// Render `err` with its full cause chain.
///
/// anyhow's `{}` Display shows only the outermost context, which hides the
/// actionable root cause (e.g. the offending path inside a wrapped
/// `RusticError`). CLI error sites use this so users see every cause level.
pub fn err_chain(err: &anyhow::Error) -> String {
    let mut s = err.to_string();
    for cause in err.chain().skip(1) {
        s.push_str(&format!("\nCaused by: {cause}"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    /// `err_chain` must render the full cause chain, not just anyhow's
    /// outermost-context `Display` (which hides the actionable root cause).
    #[test]
    fn err_chain_renders_every_cause_level() {
        let root: anyhow::Result<()> = Err(anyhow::anyhow!("root cause: bad path /etc/shadow"));
        let outer = root
            .context("while opening the config")
            .context("command failed")
            .unwrap_err();

        let rendered = err_chain(&outer);
        assert!(
            rendered.contains("command failed"),
            "outermost context missing: {rendered}"
        );
        assert!(
            rendered.contains("while opening the config"),
            "middle context missing: {rendered}"
        );
        assert!(
            rendered.contains("root cause: bad path /etc/shadow"),
            "root cause missing: {rendered}"
        );
        assert_eq!(
            rendered.matches("Caused by:").count(),
            2,
            "expected exactly 2 'Caused by:' separators: {rendered}"
        );
    }

    /// A single-level error renders without any 'Caused by:' separator.
    #[test]
    fn err_chain_single_level_has_no_separator() {
        let err = anyhow::anyhow!("just one level");
        let rendered = err_chain(&err);
        assert_eq!(rendered, "just one level");
        assert!(!rendered.contains("Caused by:"));
    }
}
