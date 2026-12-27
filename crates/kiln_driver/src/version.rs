//! kiln's version: the one source every version string, number and macro
//! reads (spec/driver.md "Version").
//!
//! The version is the workspace's `[workspace.package] version`
//! (`Cargo.toml`; every crate inherits it, so this crate's
//! `CARGO_PKG_VERSION*` is that version). `__KILN_MAJOR__`,
//! `__KILN_MINOR__` and `__KILN_PATCH__` are its three components, the
//! install layout's resource directory is `lib/kiln/<MAJOR>`
//! ([`crate::toolchain::INSTALL_RESOURCE_SUBDIR`]), and `--version`, `-v`
//! and `__VERSION__` print [`VERSION`] (`-dumpversion` prints the clang
//! compatibility version instead; spec/driver.md "Identity"). [`GIT_SHA`]
//! is the short commit the
//! binary was built from, when the build script could tell
//! (`crates/kiln_driver/build.rs`).

/// The version, `MAJOR.MINOR.PATCH[-PRE]` (semantic versioning;
/// docs/STABILITY.md).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The major version (`__KILN_MAJOR__`).
pub const MAJOR: u32 = component(env!("CARGO_PKG_VERSION_MAJOR"));

/// The minor version (`__KILN_MINOR__`).
pub const MINOR: u32 = component(env!("CARGO_PKG_VERSION_MINOR"));

/// The patch version (`__KILN_PATCH__`).
pub const PATCH: u32 = component(env!("CARGO_PKG_VERSION_PATCH"));

/// The short (12 hex digit) git commit kiln was built from: the build
/// environment's `KILN_GIT_SHA` if set, else `git rev-parse` of the
/// checkout when the crate is built inside its own git work tree. `None`
/// for a build from a source archive without either, which `--version` and
/// the crash report call `unknown`. A build after a new
/// commit or a checkout records the new one (`src/git_commit.rs`; WP-6076).
pub const GIT_SHA: Option<&str> = option_env!("KILN_BUILD_GIT_SHA");

/// The identity of this build of kiln, or `None` when the build could not
/// tell (spec/driver.md "Build identity"; WP-5749). Every file kiln stores
/// and reads back (a precompiled header, a module file with its
/// declaration image, a module cache entry) carries it, and a kiln reads
/// only those of its own identity: which overload is chosen or what a constant evaluates to
/// can change with any change of kiln, without a change of any file's
/// layout. This function is the one source of it; [`kiln_pp::bmi::same_build`]
/// is the one comparison.
///
/// It is the digest of kiln's own sources and of `resource/`, the data
/// kiln reads when it runs (`crates/kiln_driver/build.rs`), so it needs no
/// git, tells uncommitted changes apart, and is the same for `kiln++` and
/// for another program that links the same kiln. It is of the files as they
/// are when the build script runs: a source changed while kiln is built can
/// be in the binary and not in the digest until the next build. A cargo
/// feature that changes what a program means is named after it
/// (`tests/build_identity.rs` lists the features).
pub fn build_id() -> Option<&'static str> {
    if env!("KILN_BUILD_SOURCE_DIGEST").is_empty() {
        None
    } else {
        Some(match (kiln_sema::HELD_VERIFY_MUTATION, kiln_sema::ODR_VERIFY_MUTATION) {
            (false, false) => env!("KILN_BUILD_SOURCE_DIGEST"),
            (false, true) => concat!(env!("KILN_BUILD_SOURCE_DIGEST"), "+odr-verify-mutation"),
            (true, false) => concat!(env!("KILN_BUILD_SOURCE_DIGEST"), "+held-verify-mutation"),
            (true, true) => concat!(
                env!("KILN_BUILD_SOURCE_DIGEST"),
                "+held-verify-mutation+odr-verify-mutation"
            ),
        })
    }
}

/// The last line of `--version` and of `-v`: [`build_id`], its digest cut
/// to 12 digits unless `full`, and [`GIT_SHA`].
pub(crate) fn build_line(full: bool) -> String {
    build_text(build_id(), GIT_SHA, full)
}

fn build_text(id: Option<&str>, sha: Option<&str>, full: bool) -> String {
    let Some(id) = id else { return "Build: none".to_owned() };
    let (digest, mark) = id.split_at(id.find('+').unwrap_or(id.len()));
    let digest = if full { digest } else { digest.get(..12).unwrap_or(digest) };
    with_sha(&format!("Build: {digest}{mark}"), sha)
}

/// [`build_id`] as a stored file spells it: empty for none, which
/// [`kiln_pp::bmi::same_build`] never accepts.
pub(crate) fn build_field() -> &'static str {
    build_id().unwrap_or_default()
}

/// `(major, minor, patch)`.
pub const fn triple() -> (u32, u32, u32) {
    (MAJOR, MINOR, PATCH)
}

/// [`VERSION`], followed by ` (<sha>)`: [`GIT_SHA`], or `unknown`.
pub fn long_version() -> String {
    with_sha(VERSION, GIT_SHA)
}

/// The `--version` / `-v` line naming a back end built into the binary.
static BUILT_IN_BACKEND: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Sets the one line `--version` and `-v` print after the `LLVM backend:`
/// line: a wrapper binary that registers an in-process back end names it
/// and its revision (spec/driver.md "In-process back end"). The stock
/// `kiln` sets none, so its output is unchanged. Once, before the driver
/// runs.
///
/// # Errors
///
/// A line is already set: `line` is handed back.
pub fn set_built_in_backend(line: String) -> Result<(), String> {
    BUILT_IN_BACKEND.set(line)
}

/// The line [`set_built_in_backend`] set, if any.
pub fn built_in_backend() -> Option<&'static str> {
    BUILT_IN_BACKEND.get().map(String::as_str)
}

/// `text` and the commit. A build that found none says so: its line must
/// not read like that of a kiln from before the commit was shown.
fn with_sha(text: &str, sha: Option<&str>) -> String {
    format!("{text} ({})", sha.filter(|s| !s.is_empty()).unwrap_or("unknown"))
}

/// A decimal version component; a build error if Cargo ever hands over
/// anything else.
const fn component(s: &str) -> u32 {
    match u32::from_str_radix(s, 10) {
        Ok(v) => v,
        Err(_) => panic!("CARGO_PKG_VERSION_* is not a decimal number"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The components are the version's, so the macros, the resource
    /// directory and `--version` cannot disagree.
    #[test]
    fn components_match_the_version() {
        let core = VERSION.split(['-', '+']).next().unwrap();
        assert_eq!(core, format!("{MAJOR}.{MINOR}.{PATCH}"));
        assert_eq!(triple(), (MAJOR, MINOR, PATCH));
    }

    #[test]
    fn build_text_forms() {
        let id = "0123456789abcdef0123456789abcdef";
        assert_eq!(build_text(Some(id), Some("0a1b2c3"), false), "Build: 0123456789ab (0a1b2c3)");
        assert_eq!(build_text(Some(id), None, false), "Build: 0123456789ab (unknown)");
        assert_eq!(build_text(Some(id), None, true), format!("Build: {id} (unknown)"));
        let marked = format!("{id}+odr-verify-mutation");
        let short = "Build: 0123456789ab+odr-verify-mutation (unknown)";
        assert_eq!(build_text(Some(&marked), None, false), short);
        assert_eq!(build_text(None, Some("0a1b2c3"), true), "Build: none");
        let digest = env!("KILN_BUILD_SOURCE_DIGEST");
        assert!(digest.len() == 32 && digest.bytes().all(|b| b.is_ascii_hexdigit()), "{digest}");
        for (name, on) in [
            ("+held-verify-mutation", kiln_sema::HELD_VERIFY_MUTATION),
            ("+odr-verify-mutation", kiln_sema::ODR_VERIFY_MUTATION),
        ] {
            assert_eq!(build_id().unwrap().contains(name), on, "{name}");
        }
    }

    #[test]
    fn long_version_appends_the_sha() {
        assert_eq!(with_sha("1.2.3", Some("0123456789ab")), "1.2.3 (0123456789ab)");
        assert_eq!(with_sha("1.2.3", Some("")), "1.2.3 (unknown)");
        assert_eq!(with_sha("1.2.3", None), "1.2.3 (unknown)");
        assert!(long_version().starts_with(VERSION));
        if let Some(s) = GIT_SHA {
            assert!(s.len() >= 7 && s.bytes().all(|b| b.is_ascii_hexdigit()), "{s}");
        }
    }
}
