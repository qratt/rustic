#[cfg(feature = "rhai")]
use crate::error::RhaiErrorKinds;

#[cfg(feature = "rhai")]
use std::error::Error;
use std::{
    fmt::{Debug, Display},
    str::FromStr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[cfg(feature = "jq")]
use anyhow::{anyhow, bail};
use bytesize::ByteSize;
use derive_more::derive::Display;
use jiff::{ZonedDateTime, civil::Time, tz::TimeZone};
use log::warn;
use rustic_core::{
    StringList,
    repofile::{RusticTime, SnapshotFile},
};

use cached::macros::cached;
use conflate::Merge;

#[cfg(feature = "jq")]
use jaq_core::{
    Compiler, Ctx, Filter, Vars,
    data::JustLut,
    load::{Arena, File, Loader},
};
#[cfg(feature = "jq")]
use jaq_json::Val;
#[cfg(feature = "rhai")]
use rhai::{AST, Dynamic, Engine, FnPtr, serde::to_dynamic};
use serde::{Deserialize, Serialize};
use serde_with::{DisplayFromStr, serde_as};

/// A function to filter snapshots
///
/// The function is called with a [`SnapshotFile`] and must return a boolean.
#[cfg(feature = "rhai")]
#[derive(Clone, Debug)]
pub(crate) struct SnapshotFn(FnPtr, AST);

#[cfg(feature = "rhai")]
impl FromStr for SnapshotFn {
    type Err = RhaiErrorKinds;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let engine = Engine::new();
        let ast = engine.compile(s)?;
        let func = engine.eval_ast::<FnPtr>(&ast)?;
        Ok(Self(func, ast))
    }
}

#[cfg(feature = "rhai")]
impl SnapshotFn {
    /// Call the function with a [`SnapshotFile`]
    ///
    /// The function must return a boolean.
    ///
    /// # Errors
    ///
    // TODO!: add errors!
    fn call<T: Clone + Send + Sync + 'static>(
        &self,
        sn: &SnapshotFile,
    ) -> Result<T, Box<dyn Error>> {
        let engine = Engine::new();
        let sn: Dynamic = to_dynamic(sn)?;
        Ok(self.0.call::<T>(&engine, &self.1, (sn,))?)
    }
}

#[cfg(feature = "rhai")]
#[cached(key = "String", convert = r#"{ s.to_string() }"#, max_size = 1)]
fn string_to_fn(s: &str) -> Option<SnapshotFn> {
    match SnapshotFn::from_str(s) {
        Ok(filter_fn) => Some(filter_fn),
        Err(err) => {
            warn!("Error evaluating filter-fn {s}: {err}",);
            None
        }
    }
}

#[cfg(feature = "jq")]
#[derive(Clone)]
pub(crate) struct SnapshotJq(Arc<Filter<JustLut<Val>>>);

#[cfg(feature = "jq")]
impl FromStr for SnapshotJq {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let program = File { code: s, path: () };
        let loader = Loader::new(
            jaq_core::defs()
                .chain(jaq_std::defs())
                .chain(jaq_json::defs()),
        );
        let arena = Arena::default();
        let modules = loader
            .load(&arena, program)
            .map_err(|errs| anyhow!("errors loading modules in jq: {errs:?}"))?;
        let filter = Compiler::<_, JustLut<Val>>::default()
            .with_funs(
                jaq_core::funs()
                    .chain(jaq_std::funs())
                    .chain(jaq_json::funs()),
            )
            .compile(modules)
            .map_err(|errs| anyhow!("errors during compiling filters in jq: {errs:?}"))?;

        Ok(Self(Arc::new(filter)))
    }
}

#[cfg(feature = "jq")]
impl SnapshotJq {
    fn call(&self, snap: &SnapshotFile) -> Result<bool, anyhow::Error> {
        let input = serde_json::to_value(snap)?;
        let input = serde_json::from_value::<Val>(input)?;
        let ctx = Ctx::<JustLut<Val>>::new(&self.0.lut, Vars::new([]));
        let res = self
            .0
            .id
            .run((ctx, input))
            .map(|res| res.map_err(|err| anyhow!("{err:?}")))
            .next();

        match res {
            Some(Ok(Val::Bool(true))) => Ok(true),
            Some(Ok(Val::Bool(false))) => Ok(false),
            _ => bail!("expression does not return bool"),
        }
    }
}

#[cfg(feature = "jq")]
#[cached(key = "String", convert = r#"{ s.to_string() }"#, max_size = 1)]
fn string_to_jq(s: &str) -> Option<SnapshotJq> {
    match SnapshotJq::from_str(s) {
        Ok(filter_jq) => Some(filter_jq),
        Err(err) => {
            warn!("Error evaluating filter-fn {s}: {err}",);
            None
        }
    }
}

#[serde_as]
#[derive(Clone, Default, Debug, Serialize, Deserialize, Merge, clap::Parser)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct SnapshotFilter {
    /// Hostname to filter (can be specified multiple times)
    #[clap(long = "filter-host", global = true, value_name = "HOSTNAME")]
    #[merge(strategy=conflate::vec::overwrite_empty)]
    filter_hosts: Vec<String>,

    /// Label to filter (can be specified multiple times)
    #[clap(long = "filter-label", global = true, value_name = "LABEL")]
    #[merge(strategy=conflate::vec::overwrite_empty)]
    filter_labels: Vec<String>,

    /// Path list to filter (can be specified multiple times)
    #[clap(long, global = true, value_name = "PATH[,PATH,..]")]
    #[serde_as(as = "Vec<DisplayFromStr>")]
    #[merge(strategy=conflate::vec::overwrite_empty)]
    filter_paths: Vec<StringList>,

    /// Path list to filter exactly (no superset) as given (can be specified multiple times)
    #[clap(long, global = true, value_name = "PATH[,PATH,..]")]
    #[serde_as(as = "Vec<DisplayFromStr>")]
    #[merge(strategy=conflate::vec::overwrite_empty)]
    filter_paths_exact: Vec<StringList>,

    /// Tag list to filter (can be specified multiple times)
    #[clap(long, global = true, value_name = "TAG[,TAG,..]")]
    #[serde_as(as = "Vec<DisplayFromStr>")]
    #[merge(strategy=conflate::vec::overwrite_empty)]
    filter_tags: Vec<StringList>,

    /// Tag list to filter exactly (no superset) as given (can be specified multiple times)
    #[clap(long, global = true, value_name = "TAG[,TAG,..]")]
    #[serde_as(as = "Vec<DisplayFromStr>")]
    #[merge(strategy=conflate::vec::overwrite_empty)]
    filter_tags_exact: Vec<StringList>,

    /// Only use snapshots which are taken after the given given date/time
    #[serde_as(as = "Option<DisplayFromStr>")]
    #[clap(long, global = true, value_name = "DATE(TIME)")]
    #[merge(strategy=conflate::option::overwrite_none)]
    filter_after: Option<AfterDate>,

    /// Only use snapshots which are taken before the given given date/time
    #[serde_as(as = "Option<DisplayFromStr>")]
    #[clap(long, global = true, value_name = "DATE(TIME)")]
    #[merge(strategy=conflate::option::overwrite_none)]
    filter_before: Option<BeforeDate>,

    /// Only use snapshots with total size in given range
    #[serde_as(as = "Option<DisplayFromStr>")]
    #[clap(long, global = true, value_name = "SIZE")]
    #[merge(strategy=conflate::option::overwrite_none)]
    filter_size: Option<SizeRange>,

    /// Only use snapshots with size added to the repo in given range
    #[serde_as(as = "Option<DisplayFromStr>")]
    #[clap(long, global = true, value_name = "SIZE")]
    #[merge(strategy=conflate::option::overwrite_none)]
    filter_size_added: Option<SizeRange>,

    /// Only use the last COUNT snapshots for each group
    #[serde_as(as = "Option<DisplayFromStr>")]
    #[clap(long, global = true, value_name = "COUNT")]
    #[merge(strategy=conflate::option::overwrite_none)]
    filter_last: Option<usize>,

    /// Function to filter snapshots
    #[cfg(feature = "rhai")]
    #[clap(long, global = true, value_name = "FUNC")]
    #[serde_as(as = "Option<DisplayFromStr>")]
    #[merge(strategy=conflate::option::overwrite_none)]
    filter_fn: Option<String>,

    /// jq to filter snapshots
    #[cfg(feature = "jq")]
    #[clap(long, global = true, value_name = "JQ")]
    #[serde_as(as = "Option<DisplayFromStr>")]
    #[merge(strategy=conflate::option::overwrite_none)]
    filter_jq: Option<String>,

    /// Records `filter_fn`/`filter_jq` predicate **evaluation errors** (as opposed to
    /// clean `false` results). A predicate error is not a clean exclusion: treating it as
    /// "no match" silently re-points `latest` resolution to an older snapshot (and makes
    /// `forget`/`copy`/`restore` act on the wrong snapshot, rc=0). Consumers that resolve
    /// snapshots should check [`Self::take_eval_errors`] after a filtering pass and fail
    /// loud if any error was recorded. Shared via `Arc` so the filter stays `Sync` (it is
    /// handed to `Send + Sync` closures) while errors are recorded through `&self`.
    #[serde(skip)]
    #[clap(skip)]
    #[merge(skip)]
    eval_errors: Arc<EvalErrors>,
}

/// A `filter_fn`/`filter_jq` predicate that errored while evaluating one snapshot.
#[derive(Debug, Clone)]
pub struct SnapshotEvalError {
    /// The snapshot the predicate errored on.
    pub snapshot_id: String,
    /// Which predicate errored (`filter-fn` or `filter-jq`).
    pub predicate: &'static str,
    /// The error message.
    pub error: String,
}

impl Display for SnapshotEvalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Error evaluating {} for snapshot {}: {}",
            self.predicate, self.snapshot_id, self.error
        )
    }
}

/// Thread-safe collector for [`SnapshotEvalError`]s (see [`SnapshotFilter::eval_errors`]).
#[derive(Debug, Default)]
pub struct EvalErrors {
    errors: std::sync::Mutex<Vec<SnapshotEvalError>>,
    /// Fast path: set once an error was recorded, so `matches` need not lock the mutex.
    any: AtomicBool,
}

impl EvalErrors {
    fn push(&self, error: SnapshotEvalError) {
        self.any.store(true, Ordering::Relaxed);
        if let Ok(mut errors) = self.errors.lock() {
            errors.push(error);
        }
    }

    fn take(&self) -> Vec<SnapshotEvalError> {
        self.any.store(false, Ordering::Relaxed);
        self.errors
            .lock()
            .map(|mut errors| std::mem::take(&mut *errors))
            .unwrap_or_default()
    }
}

impl SnapshotFilter {
    /// Check if a [`SnapshotFile`] matches the filter
    ///
    /// # Arguments
    ///
    /// * `snapshot` - The snapshot to check
    ///
    /// # Returns
    ///
    /// `true` if the snapshot matches the filter, `false` otherwise
    #[must_use]
    pub fn matches(&self, snapshot: &SnapshotFile) -> bool {
        #[cfg(feature = "rhai")]
        if let Some(filter_fn) = &self.filter_fn
            && let Some(func) = string_to_fn(filter_fn)
        {
            match func.call::<bool>(snapshot) {
                Ok(result) => {
                    if !result {
                        return false;
                    }
                }
                Err(err) => {
                    warn!(
                        "Error evaluating filter-fn for snapshot {}: {err}",
                        snapshot.id
                    );
                    self.record_eval_error("filter-fn", snapshot, err.to_string());
                    return false;
                }
            }
        }
        #[cfg(feature = "jq")]
        if let Some(filter_jq) = &self.filter_jq
            && let Some(jq) = string_to_jq(filter_jq)
        {
            match jq.call(snapshot) {
                Ok(result) => {
                    if !result {
                        return false;
                    }
                }
                Err(err) => {
                    warn!(
                        "Error evaluating filter-jq for snapshot {}: {err}",
                        snapshot.id
                    );
                    self.record_eval_error("filter-jq", snapshot, err.to_string());
                    return false;
                }
            }
        }

        // For the `Option`s we check if the option is set and the condition is not matched. In this case we can early return false.
        if matches!(&self.filter_after, Some(after) if !after.matches(&snapshot.time))
            || matches!(&self.filter_before, Some(before) if !before.matches(&snapshot.time))
            || matches!((&self.filter_size,&snapshot.summary), (Some(size),Some(summary)) if !size.matches(summary.total_bytes_processed))
            || matches!((&self.filter_size_added,&snapshot.summary), (Some(size),Some(summary)) if !size.matches(summary.data_added))
        {
            return false;
        }

        // For the the `Vec`s we have two possibilities:
        // - There exists a suitable matches method on the snapshot item
        //   (this automatically handles empty filter correctly):
        snapshot.paths.matches(&self.filter_paths)
            && snapshot.tags.matches(&self.filter_tags)
        //  - manually check if the snapshot item is contained in the `Vec`
        //    but only if the `Vec` is not empty.
        //    If it is empty, no condition is given.
            && (self.filter_paths_exact.is_empty()
                || self.filter_paths_exact.contains(&snapshot.paths))
            && (self.filter_tags_exact.is_empty()
                || self.filter_tags_exact.contains(&snapshot.tags))
            && (self.filter_hosts.is_empty() || self.filter_hosts.contains(&snapshot.hostname))
            && (self.filter_labels.is_empty() || self.filter_labels.contains(&snapshot.label))
    }

    /// Validate that the `filter_fn`/`filter_jq` predicates compile.
    ///
    /// A predicate that fails to **compile** (a syntax error, e.g. an unbalanced paren) is
    /// silently skipped by [`Self::matches`] (`string_to_fn`/`string_to_jq` return `None` on a
    /// parse error), which would disable the filter entirely and make selection/destructive
    /// commands (`forget`, `prune`, `copy`, `restore latest`, …) act on the *full* snapshot set
    /// instead of the filtered one. Call this before acting on snapshots so a typo'd filter is a
    /// hard error (rc != 0) rather than silent filter-disablement.
    ///
    /// # Errors
    ///
    /// Returns an error if `filter_fn` or `filter_jq` is set but does not compile.
    pub fn validate(&self) -> anyhow::Result<()> {
        #[cfg(feature = "rhai")]
        if let Some(filter_fn) = &self.filter_fn {
            let _ = SnapshotFn::from_str(filter_fn)
                .map_err(|err| anyhow::anyhow!("invalid --filter-fn `{filter_fn}`: {err}"))?;
        }
        #[cfg(feature = "jq")]
        if let Some(filter_jq) = &self.filter_jq {
            let _ = SnapshotJq::from_str(filter_jq)
                .map_err(|err| anyhow::anyhow!("invalid --filter-jq `{filter_jq}`: {err}"))?;
        }
        Ok(())
    }

    fn record_eval_error(&self, predicate: &'static str, snapshot: &SnapshotFile, error: String) {
        self.eval_errors.push(SnapshotEvalError {
            snapshot_id: snapshot.id.to_string(),
            predicate,
            error,
        });
    }

    /// Take (and clear) the predicates' evaluation errors recorded since the last call.
    ///
    /// A predicate that **errors evaluating** a snapshot is not a clean "no match": if
    /// resolution then silently skips that snapshot, `latest` re-points to an older one and
    /// destructive commands (`forget`, `copy`, `restore`) act on the wrong snapshot at
    /// rc=0. Call this after a filtering/resolution pass over snapshots and fail loud on a
    /// non-empty result. (A predicate that cleanly returns `false` still excludes without
    /// recording anything.)
    #[must_use]
    pub fn take_eval_errors(&self) -> Vec<SnapshotEvalError> {
        self.eval_errors.take()
    }

    /// Fail loud if any `filter_fn`/`filter_jq` predicate **errored evaluating** a snapshot
    /// during the preceding filtering/resolution pass (see [`Self::take_eval_errors`]).
    ///
    /// # Errors
    ///
    /// Returns an error naming every errored snapshot/predicate if any were recorded.
    pub fn check_eval_errors(&self) -> anyhow::Result<()> {
        let errors = self.take_eval_errors();
        if errors.is_empty() {
            return Ok(());
        }
        let details = errors
            .iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; ");
        anyhow::bail!(
            "snapshot filter predicate(s) errored while evaluating snapshot(s) - \
             refusing to silently skip them (that would re-point `latest`/selection to a \
             different snapshot): {details}"
        )
    }

    pub fn post_process(&self, snapshots: &mut Vec<SnapshotFile>) {
        snapshots.sort_unstable();
        if let Some(last) = self.filter_last {
            let count = snapshots.len();
            if last < count {
                let new = snapshots.split_off(count - last);
                let _ = std::mem::replace(snapshots, new);
            }
        }
    }
}

#[derive(Debug, Clone, Display)]
struct AfterDate(ZonedDateTime);

impl AfterDate {
    fn matches(&self, datetime: &ZonedDateTime) -> bool {
        &self.0 < datetime
    }
}

impl FromStr for AfterDate {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(RusticTime::parse(s, Time::MAX, TimeZone::system())?))
    }
}

#[derive(Debug, Clone, Display)]
struct BeforeDate(ZonedDateTime);

impl BeforeDate {
    fn matches(&self, datetime: &ZonedDateTime) -> bool {
        datetime < self.0
    }
}

impl FromStr for BeforeDate {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(RusticTime::parse_system(s)?))
    }
}

#[derive(Debug, Clone)]
struct SizeRange {
    from: Option<ByteSize>,
    to: Option<ByteSize>,
}

impl SizeRange {
    fn matches(&self, size: u64) -> bool {
        // The matches-expression is only true if the `Option` is `Some` and the size is smaller than from.
        // Hence, !matches is true either if `self.from` is `None` or if the size >= the values
        !matches!(self.from, Some(from) if size < from.0)
        // same logic here, but smaller and greater swapped.
            && !matches!(self.to, Some(to) if size > to.0)
    }
}

fn parse_size(s: &str) -> Result<Option<ByteSize>, String> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    Ok(Some(s.parse()?))
}

impl FromStr for SizeRange {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (from, to) = match s.split_once("..") {
            Some((s1, s2)) => (parse_size(s1)?, parse_size(s2)?),
            None => (parse_size(s)?, None),
        };
        Ok(Self { from, to })
    }
}

impl Display for SizeRange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(from) = self.from {
            Display::fmt(&from.display(), f)?;
        }
        f.write_str("..")?;
        if let Some(to) = self.to {
            Display::fmt(&to.display(), f)?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case("..", None, None)]
    #[case("10", Some(10), None)]
    #[case("..10k", None, Some(10_000))]
    #[case("1MB..", Some(1_000_000), None)]
    #[case("1 MB .. 1 GiB", Some(1_000_000), Some(1_073_741_824))]
    #[case("10 .. 20 ", Some(10), Some(20))]
    #[case(" 2G ", Some(2_000_000_000), None)]
    fn size_range_from_str(
        #[case] input: SizeRange,
        #[case] from: Option<u64>,
        #[case] to: Option<u64>,
    ) {
        assert_eq!(input.from.map(|v| v.0), from);
        assert_eq!(input.to.map(|v| v.0), to);
    }

    #[cfg(feature = "jq")]
    #[test]
    fn jq_filter_matches_snapshot() {
        let mut snapshot = SnapshotFile::default();
        snapshot.hostname = "host".to_owned();

        let filter = SnapshotJq::from_str(".hostname == \"host\"").unwrap();

        assert!(filter.call(&snapshot).unwrap());
    }

    /// #12b regression: a filter that fails to COMPILE must be reported by `validate()`, not
    /// silently skipped by `matches()` (which would disable the filter and make selection /
    /// destructive commands act on the full snapshot set).
    #[cfg(feature = "jq")]
    #[test]
    fn validate_rejects_uncompilable_jq_filter() {
        // a valid filter validates Ok
        let ok = SnapshotFilter {
            filter_jq: Some("select(.description == \"x\")".to_string()),
            ..Default::default()
        };
        assert!(ok.validate().is_ok());

        // an unbalanced paren (a trivial typo) fails to compile -> validate() errors
        let bad = SnapshotFilter {
            filter_jq: Some("select(.description == \"x\"".to_string()),
            ..Default::default()
        };
        let err = bad.validate().unwrap_err();
        assert!(
            err.to_string().contains("invalid --filter-jq"),
            "expected an 'invalid --filter-jq' error, got: {err}"
        );
    }

    /// `matches()` on an uncompilable filter silently matches everything (the #12b mechanism):
    /// `string_to_jq` returns `None`, so the criterion is skipped. This pins the *why* behind
    /// `validate()` — without validation, such a filter would not constrain selection at all.
    #[cfg(feature = "jq")]
    #[test]
    fn uncompilable_jq_filter_is_silently_skipped_by_matches() {
        use rustic_core::repofile::SnapshotFile;
        let snap = SnapshotFile::default();
        let bad = SnapshotFilter {
            filter_jq: Some("select(.description == \"x\"".to_string()),
            ..Default::default()
        };
        // the broken filter matches everything (criterion skipped) -> validate() is required
        assert!(bad.matches(&snap));
        assert!(bad.validate().is_err());
    }

    /// #12a regression: a `filter_jq` predicate that **errors evaluating** a snapshot must be
    /// recorded (not silently treated as a clean `false`), so resolution can fail loud instead
    /// of re-pointing `latest` to an older snapshot.
    #[cfg(feature = "jq")]
    #[test]
    fn eval_error_jq_filter_is_recorded_and_reported() {
        use rustic_core::repofile::SnapshotFile;
        let snap = SnapshotFile::default();
        // errors on every snapshot (the `error` builtin)
        let filter = SnapshotFilter {
            filter_jq: Some("error(\"boom\")".to_string()),
            ..Default::default()
        };
        // the erroring predicate still returns false (the #12a mechanism: error == no match)
        assert!(!filter.matches(&snap));
        // ... but the error is recorded, and check_eval_errors() fails loud
        let errors = filter.take_eval_errors();
        assert_eq!(
            errors.len(),
            1,
            "expected one recorded eval error, got: {errors:?}"
        );
        assert_eq!(errors[0].predicate, "filter-jq");
        assert!(
            filter.take_eval_errors().is_empty(),
            "take_eval_errors must clear"
        );
        assert!(filter.check_eval_errors().is_ok());

        // re-trigger and check the loud path
        assert!(!filter.matches(&snap));
        let err = filter.check_eval_errors().unwrap_err();
        assert!(
            err.to_string()
                .contains("snapshot filter predicate(s) errored"),
            "expected a loud eval-error error, got: {err}"
        );
    }

    /// A predicate that cleanly returns `false` excludes the snapshot WITHOUT recording an
    /// error — `check_eval_errors()` must stay Ok (the lenient-exclusion use case is kept).
    #[cfg(feature = "jq")]
    #[test]
    fn clean_false_jq_filter_records_nothing() {
        use rustic_core::repofile::SnapshotFile;
        let snap = SnapshotFile::default();
        let filter = SnapshotFilter {
            filter_jq: Some("false".to_string()),
            ..Default::default()
        };
        assert!(!filter.matches(&snap));
        assert!(filter.take_eval_errors().is_empty());
        assert!(filter.check_eval_errors().is_ok());
    }
}
