//! WP-5431, spec/ast.md §4.3.1 A5: a guard-style configuration macro
//! (`#ifndef CHECK / #include <assert.h> / #define CHECK(e, m) assert(...)`,
//! reduced from real code) is an open alias. Its target `assert` is a
//! platform name that is not open, so A3' forbids an external definition
//! of it and A2'(ii) makes every unread platform definition transparent:
//! the alias names only itself, `Known({CHECK})`, under discovery and under
//! an allowlist that contains `CHECK`. The per-command neutrality query
//! closes the same alias (with A6, recording A2'). Each refusing twin
//! breaks one condition of that rule and keeps `Unknown(MacroAlias)`.

use std::collections::BTreeSet;

use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    ExternalMacroNeutrality, PlacementHazardReport, PlacementOptions, PlacementReason,
    external_macro_neutrality_with_options, placement_admissible_with_options, placement_hazards,
};
use kiln_pp::PpRecordScope;

use super::scratch;

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

/// A platform `<assert.h>` shaped like the C library's: both `NDEBUG` arms
/// define `assert`, and the void cast has a skipped alternative.
const PLAT: &str = "\
#ifdef _PLAT_ASSERT_H
# undef _PLAT_ASSERT_H
# undef assert
# undef __ASSERT_VOID_CAST
#endif
#define _PLAT_ASSERT_H 1
#if defined __cplusplus
# define __ASSERT_VOID_CAST static_cast<void>
#else
# define __ASSERT_VOID_CAST (void)
#endif
#ifdef NDEBUG
# define assert(expr) (__ASSERT_VOID_CAST (0))
#else
void __assert_fail(const char *, const char *, unsigned, const char *);
# define assert(expr) (static_cast<bool>(expr) ? void(0) \\
    : __assert_fail(#expr, __FILE__, __LINE__, __ASSERT_FUNCTION))
# define __ASSERT_FUNCTION __extension__ __PRETTY_FUNCTION__
#endif
";

const CFG: &str = "\
#ifndef CFG_H
#define CFG_H
#ifndef CHECK
#include <plat_assert.h>
#define CHECK(e, m) assert((e) && (m))
#endif
#define NS_BEGIN namespace lib { namespace id {
#define NS_END } }
#endif
";

const UTIL: &str = "\
#ifndef UTIL_H
#define UTIL_H
#include \"cfg.h\"
NS_BEGIN
inline void check(int p) { CHECK(p, \"p\"); }
NS_END
#endif
";

const DEM: &str = "\
#ifndef DEM_H
#define DEM_H
#include \"cfg.h\"
#include \"util.h\"
NS_BEGIN
struct A;
NS_END
#endif
";

const CUT: &str = "NS_BEGIN\nstruct A;";

/// One unit: the platform header, `cfg.h`, `util.h`, extra user headers
/// and extra command-line arguments.
struct Case<'a> {
    label: &'a str,
    plat: String,
    cfg: String,
    util: String,
    extra: Vec<(&'a str, &'a str)>,
    tail: &'a str,
    args: Vec<&'a str>,
}

impl<'a> Case<'a> {
    fn new(label: &'a str) -> Self {
        Self {
            label,
            plat: PLAT.to_owned(),
            cfg: CFG.to_owned(),
            util: UTIL.to_owned(),
            extra: Vec::new(),
            tail: "",
            args: Vec::new(),
        }
    }

    fn plat(mut self, from: &str, to: &str) -> Self {
        assert!(self.plat.contains(from), "{}: {from}", self.label);
        self.plat = self.plat.replacen(from, to, 1);
        self
    }

    fn cfg(mut self, from: &str, to: &str) -> Self {
        assert!(self.cfg.contains(from), "{}: {from}", self.label);
        self.cfg = self.cfg.replacen(from, to, 1);
        self
    }

    fn util(mut self, from: &str, to: &str) -> Self {
        assert!(self.util.contains(from), "{}: {from}", self.label);
        self.util = self.util.replacen(from, to, 1);
        self
    }

    fn file(mut self, name: &'a str, text: &'a str) -> Self {
        self.extra.push((name, text));
        self
    }

    fn tail(mut self, text: &'a str) -> Self {
        self.tail = text;
        self
    }

    fn arg(mut self, arg: &'a str) -> Self {
        self.args.push(arg);
        self
    }

    /// Runs the unit under each compat level, with and without `-DNDEBUG`
    /// unless the case names `NDEBUG` itself, and checks `expect`.
    fn expect(&self, expect: &[impl AsRef<str>]) {
        let expect: Vec<&str> = expect.iter().map(AsRef::as_ref).collect();
        let ndebug: &[&[&str]] = if self.args.iter().any(|a| a.contains("NDEBUG")) {
            &[&[]]
        } else {
            &[&[], &["-DNDEBUG"]]
        };
        for compat in COMPATS {
            for more in ndebug {
                let mut args = self.args.clone();
                args.extend_from_slice(more);
                let got = self.run(compat, &args);
                assert_eq!(got, expect, "{} {compat} {args:?}", self.label);
            }
        }
    }

    fn run(&self, compat: &str, args: &[&str]) -> Vec<String> {
        let dir = scratch::scratch(&format!("wp5431-{}", self.label));
        let sys = dir.join("sys");
        std::fs::create_dir_all(&sys).unwrap();
        std::fs::write(sys.join("plat_assert.h"), &self.plat).unwrap();
        std::fs::write(dir.join("cfg.h"), &self.cfg).unwrap();
        std::fs::write(dir.join("util.h"), &self.util).unwrap();
        std::fs::write(dir.join("dem.h"), DEM).unwrap();
        for (name, text) in &self.extra {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let unit = format!("#include \"dem.h\"\n{}int main() {{ return 0; }}\n", self.tail);
        std::fs::write(dir.join("unit.cpp"), unit).unwrap();
        let mut opts = FrontEndOptions::default();
        opts.working_directory = Some((*dir).clone());
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        opts.pp_record_resolve_skipped = true;
        opts.decl_extents = true;
        let mut command: Vec<String> = vec![
            "-std=c++17".into(),
            compat.into(),
            "-I".into(),
            dir.to_string_lossy().into_owned(),
            "-isystem".into(),
            sys.to_string_lossy().into_owned(),
            "-fsyntax-only".into(),
        ];
        command.extend(args.iter().map(|a| (*a).to_owned()));
        command.push("unit.cpp".into());
        let res = run_front_end("kiln++", &command, opts, |fe| {
            super::wp6968::front(fe);
            summary(fe)
        })
        .unwrap();
        assert_eq!((res.errors, res.driver_errors), (0, 0), "{} {compat} {args:?}", self.label);
        res.value.unwrap()
    }
}

fn names(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|&s| s.to_owned()).collect()
}

/// The option sets of the summary, in order.
fn passes() -> [(&'static str, PlacementOptions); 5] {
    [
        ("off", PlacementOptions::off()),
        ("allow", PlacementOptions::with_a5_allowlist(names(&["CHECK"]))),
        ("allow+a7", PlacementOptions::with_a5_allowlist(names(&["CHECK"])).with_a7_discover_all()),
        ("allow-target", PlacementOptions::with_a5_allowlist(names(&["assert", "NDEBUG"]))),
        ("discover", PlacementOptions::with_a5_discover_all()),
    ]
}

/// One line per placement pass at the cut, then the neutrality of `CHECK`
/// with A6 off and on.
fn summary(fe: &FrontEnd<'_, '_>) -> Vec<String> {
    let pp = fe.pp.record().unwrap();
    let file = fe.sm.file_ids().find(|&id| fe.sm.file_name(id).ends_with("/dem.h")).expect("dem.h");
    let at = u32::try_from(DEM.find(CUT).unwrap()).unwrap();
    let mut out = Vec::new();
    for (label, opts) in passes() {
        let normal = placement_admissible_with_options(fe.ast, fe.sm, pp, file, at, &opts);
        let report = placement_hazards(fe.ast, fe.sm, pp, file, at, &opts);
        assert_eq!(normal, report.verdict, "{label}");
        out.push(format!("{label}: {}", outcome(&report)));
    }
    for (label, opts) in [
        ("neutral", PlacementOptions::off()),
        ("neutral+a6", PlacementOptions::with_a6()),
        (
            "neutral+allow+a6",
            PlacementOptions::with_a5_allowlist(names(&["CHECK"]))
                .with_a6_observed_configurations(true),
        ),
    ] {
        let ev = external_macro_neutrality_with_options(fe.ast, fe.sm, pp, "CHECK", &opts);
        let verdict = match &ev.verdict {
            ExternalMacroNeutrality::HeadNeutral => "HeadNeutral".to_owned(),
            ExternalMacroNeutrality::NonNeutral(p) => format!("NonNeutral({:?})", p.reason),
            ExternalMacroNeutrality::Unknown(r) => format!("Unknown({r:?})"),
        };
        out.push(format!("{label}: {verdict} {:?}", ev.assumptions.tags()));
    }
    out
}

/// The verdict at the cut: the evidence's A5 set, or the reason kind and
/// the first blocking hazard's rule, A5 payload, and raising `file:line`.
fn outcome(report: &PlacementHazardReport) -> String {
    match &report.verdict {
        Ok(ev) => format!("ok {:?} a5={:?}", ev.assumptions.tags(), ev.assumed_external_macros),
        Err(reason) => {
            let kind = match reason {
                PlacementReason::ConditionalArmChangesScope { .. } => "ConditionalArmChangesScope",
                _ => "other",
            };
            let h = report.blocking_hazards().next().expect("a blocking hazard");
            let site = h.raising_site.as_ref().map_or_else(String::new, |s| {
                let file = s.file.rsplit('/').next().unwrap_or_default();
                format!("{file}:{}", s.line)
            });
            format!(
                "err {kind} {:?} a5={:?} unknown={:?}/{:?} at {site}",
                h.rule, h.a5_macros, h.a5_unknown_reason, h.a5_unknown_macro
            )
        }
    }
}

/// Admitted at the cut: the allowlist `{CHECK}` suffices, an allowlist of
/// the target's names does not, and discovery reports exactly `{CHECK}`.
fn admitted() -> Vec<String> {
    [
        r#"off: err ConditionalArmChangesScope A5ExternalMacro a5=Known({"CHECK"}) unknown=None/None at util.h:5"#,
        r#"allow: ok ["A5-external-defs-neutral"] a5=Known({"CHECK"})"#,
        r#"allow+a7: ok ["A5-external-defs-neutral"] a5=Known({"CHECK"})"#,
        r#"allow-target: err ConditionalArmChangesScope A5ExternalMacro a5=Known({"CHECK"}) unknown=None/None at util.h:5"#,
        r#"discover: ok ["A5-external-defs-neutral"] a5=Known({"CHECK"})"#,
        "neutral: Unknown(MacroAlias) []",
        r#"neutral+a6: HeadNeutral ["A2'-platform"]"#,
        r#"neutral+allow+a6: HeadNeutral ["A2'-platform"]"#,
    ]
    .map(str::to_owned)
    .to_vec()
}

/// Refused fail-closed: the alias keeps `Unknown(MacroAlias)` at the use on
/// `util.h` line `line`, under every allowlist; `neutral` is the
/// neutrality verdict of `CHECK` (no assumption recorded).
fn refused(line: u32, neutral: &str) -> Vec<String> {
    let err = format!(
        r#"err ConditionalArmChangesScope A5ExternalMacro a5=Unknown unknown=Some(MacroAlias)/Some("CHECK") at util.h:{line}"#
    );
    vec![
        format!("off: {err}"),
        format!("allow: {err}"),
        format!("allow+a7: {err}"),
        format!("allow-target: {err}"),
        r#"discover: ok ["A5-external-defs-neutral"] a5=Unknown"#.to_owned(),
        format!("neutral: {neutral} []"),
        format!("neutral+a6: {neutral} []"),
        format!("neutral+allow+a6: {neutral} []"),
    ]
}

/// The reduced guard-style configuration macro: `CHECK` names only itself,
/// with `-DNDEBUG` (assert's `NDEBUG` arm) and without it alike, and the
/// neutrality query agrees once A6 lets it record A2'.
#[test]
fn wp5431_demangle_config_shape_admitted() {
    Case::new("base").expect(&admitted());
}

/// A target that stringizes its argument yields a string literal: no scope
/// token, still closed.
#[test]
fn wp5431_target_stringizing_argument_admitted() {
    Case::new("target-stringizes-args")
        .plat("(__ASSERT_VOID_CAST (0))", "(__ASSERT_VOID_CAST (sizeof(#expr)))")
        .arg("-DNDEBUG")
        .expect(&admitted());
}

/// Likewise an alias that stringizes one of its own arguments.
#[test]
fn wp5431_alias_stringizing_argument_admitted() {
    Case::new("alias-stringizes-args")
        .cfg("assert((e) && (m))", "assert((e) && #m)")
        .util("CHECK(p, \"p\");", "CHECK(p, p);")
        .expect(&admitted());
}

/// A2'(ii) assumes platform definitions transparent (only a Rule B break is
/// checked, as for any platform name): a skipped platform alternative
/// spelling `namespace` is assumed away here exactly as for a direct use
/// of `assert` (the companion case).
#[test]
fn wp5431_skipped_platform_scope_keyword_is_assumed() {
    let direct = [
        "off: ok [] a5=None",
        "allow: ok [] a5=None",
        "allow+a7: ok [] a5=None",
        "allow-target: ok [] a5=None",
        "discover: ok [] a5=None",
        "neutral: Unknown(MacroAlias) []",
        r#"neutral+a6: HeadNeutral ["A2'-platform"]"#,
        r#"neutral+allow+a6: HeadNeutral ["A2'-platform"]"#,
    ];
    Case::new("direct-scope-keyword")
        .plat("# define __ASSERT_VOID_CAST (void)", "# define __ASSERT_VOID_CAST namespace")
        .util("CHECK(p, \"p\");", "assert(p);")
        .expect(&direct);
    Case::new("scope-keyword-target")
        .plat("# define __ASSERT_VOID_CAST (void)", "# define __ASSERT_VOID_CAST namespace")
        .expect(&admitted());
}

/// The neutrality query credits only the alias's own target: a second
/// platform name in the alias's arguments still leaves `Unknown`, while
/// placement closes both platform names.
#[test]
fn wp5431_second_reference_stays_unknown_in_neutrality() {
    Case::new("second-platform-ref")
        .cfg("assert((e) && (m))", "assert((e) && (__ASSERT_VOID_CAST (m), true))").expect(
        &[
            r#"off: err ConditionalArmChangesScope A5ExternalMacro a5=Known({"CHECK"}) unknown=None/None at util.h:5"#,
            r#"allow: ok ["A5-external-defs-neutral"] a5=Known({"CHECK"})"#,
            r#"allow+a7: ok ["A5-external-defs-neutral"] a5=Known({"CHECK"})"#,
            r#"allow-target: err ConditionalArmChangesScope A5ExternalMacro a5=Known({"CHECK"}) unknown=None/None at util.h:5"#,
            r#"discover: ok ["A5-external-defs-neutral"] a5=Known({"CHECK"})"#,
            "neutral: Unknown(MacroAlias) []",
            "neutral+a6: Unknown(MacroAlias) []",
            "neutral+allow+a6: Unknown(MacroAlias) []",
        ],
    );
}

/// The target also has a user definition: not a platform name.
#[test]
fn wp5431_user_defined_target_refused() {
    Case::new("user-target")
        .cfg("#include <plat_assert.h>\n", "#include <plat_assert.h>\n#include \"uassert.h\"\n")
        .file("uassert.h", "#define assert(expr) (__ASSERT_VOID_CAST (0))\n")
        .arg("-DNDEBUG")
        .expect(&refused(5, "Unknown(MacroAlias)"));
}

/// The target has only a user definition (the neutrality query proves that
/// one directly).
#[test]
fn wp5431_user_only_target_refused() {
    Case::new("user-only-target")
        .cfg("#include <plat_assert.h>\n", "#include \"uassert.h\"\n")
        .file("uassert.h", "#define assert(expr) ((void)0)\n")
        .expect(&refused(5, "HeadNeutral"));
}

/// A target with no definition at all is left to A2'(iii) and not closed.
#[test]
fn wp5431_undefined_target_refused() {
    Case::new("absent-target")
        .cfg("#include <plat_assert.h>\n", "inline void check_impl(bool) {}\n")
        .cfg("assert((e) && (m))", "check_impl((e) && (m))")
        .expect(&refused(5, "Unknown(MacroAlias)"));
}

/// A target whose only read `#define` is malformed user text has no
/// platform definition.
#[test]
fn wp5431_target_without_platform_definition_refused() {
    Case::new("malformed-user-target")
        .cfg("assert((e) && (m))", "check_impl((e) && (m))")
        .cfg("#define NS_BEGIN", "inline void check_impl(bool) {}\n#define NS_BEGIN")
        .tail("#ifdef NEVER_SET\n#define check_impl(\n#endif\n")
        .expect(
            &[
                &refused(5, "Unknown(MacroAlias)")[..4],
                &["discover: err other R4H4GapInclude a5=None unknown=None/None at dem.h:3"
                    .to_owned()],
                &refused(5, "Unknown(MacroAlias)")[5..],
            ]
            .concat(),
        );
}

/// User text tests the target's definedness: it is open.
#[test]
fn wp5431_tested_target_refused() {
    Case::new("tested-target")
        .util("NS_BEGIN\n", "#ifdef assert\n#endif\nNS_BEGIN\n")
        .expect(&refused(7, "Unknown(MacroAlias)"));
}

/// `-U` names the target: it is open.
#[test]
fn wp5431_undefined_on_command_line_target_refused() {
    Case::new("undef-cmdline-target").arg("-Uassert").expect(&refused(5, "Unknown(MacroAlias)"));
}

/// `-D` names the target: it is open (the observer could define it).
#[test]
fn wp5431_defined_on_command_line_target_refused() {
    Case::new("define-cmdline-target")
        .arg("-Dassert(x)=((void)0)")
        .expect(&refused(5, "Unknown(MacroAlias)"));
}

/// A user `#undef` of the target.
#[test]
fn wp5431_user_undef_target_refused() {
    Case::new("undef-target")
        .util("NS_END\n", "NS_END\n#undef assert\n")
        .expect(&refused(5, "Unknown(MacroAlias)"));
}

/// A `push_macro`/`pop_macro` of the target.
#[test]
fn wp5431_pushed_target_refused() {
    Case::new("pushed-target")
        .util("NS_END\n", "NS_END\n#pragma push_macro(\"assert\")\n#pragma pop_macro(\"assert\")\n")
        .expect(&refused(5, "Unknown(MacroAlias)"));
}

/// A platform name in the target's closure has object-like and
/// function-like definitions: not head-neutral.
#[test]
fn wp5431_mixed_target_refused() {
    Case::new("mixed-target")
        .plat("# define __ASSERT_VOID_CAST (void)", "# define __ASSERT_VOID_CAST(x) (void)(x)")
        .expect(&refused(5, "Unknown(MacroAlias)"));
}

/// The target's definition reaches a user-defined name.
#[test]
fn wp5431_chain_to_user_name_refused() {
    Case::new("user-in-chain")
        .plat("__extension__ __PRETTY_FUNCTION__", "USER_FUNCTION_NAME")
        .cfg("#ifndef CHECK\n", "#define USER_FUNCTION_NAME __func__\n#ifndef CHECK\n")
        .expect(&refused(5, "Unknown(MacroAlias)"));
}

/// The target's skipped definition reaches an undefined name that user
/// text tests: open, so A2'(iii) does not hold.
#[test]
fn wp5431_chain_to_open_name_refused() {
    Case::new("open-in-chain")
        .plat(
            "# define __ASSERT_VOID_CAST (void)",
            "# define __ASSERT_VOID_CAST (void) ASSERT_HOOK",
        )
        .util("NS_END\n", "NS_END\n#ifdef ASSERT_HOOK\n#endif\n")
        .expect(&refused(5, "Unknown(MacroAlias)"));
}

/// Two read definitions of the alias: only a single replacement list is
/// closed.
#[test]
fn wp5431_differing_alias_refused() {
    Case::new("differing-alias").cfg(
        "#define CHECK(e, m) assert((e) && (m))\n",
        "#ifdef CHECK_ALT\n#define CHECK(e, m) assert(e)\n#else\n#define CHECK(e, m) assert((e) && (m))\n#endif\n",
    ).expect(&refused(5, "Unknown(MacroAlias)"));
}

/// An alias whose target is another (open, user) alias. Per command the
/// inner alias closes, so neutrality is head-neutral with A2'.
#[test]
fn wp5431_alias_to_user_alias_refused() {
    Case::new("alias-to-user-alias").cfg(
        "#define CHECK(e, m) assert((e) && (m))\n",
        "#define CHECK(e, m) CHECK2(e, m)\n#endif\n#ifndef CHECK2\n#define CHECK2(e, m) assert((e) && (m))\n",
    ).expect(
        &[
            &refused(5, "Unknown(MacroAlias)")[..6],
            &[
                r#"neutral+a6: HeadNeutral ["A2'-platform"]"#.to_owned(),
                r#"neutral+allow+a6: HeadNeutral ["A2'-platform"]"#.to_owned(),
            ],
        ]
        .concat(),
    );
}

/// A `-D` of the alias itself differs from its read definition.
#[test]
fn wp5431_alias_on_command_line_refused() {
    Case::new("alias-on-cmdline").arg("-DCHECK(e,m)=((void)0)").expect(
        &[
            &refused(5, "Unknown(SkippedDefine)")[..4],
            &[r#"discover: ok ["A2'-platform", "A5-external-defs-neutral"] a5=Unknown"#.to_owned()],
            &refused(5, "Unknown(SkippedDefine)")[5..],
        ]
        .concat(),
    );
}

/// An alias pasting its own arguments is unstable (R2); only A7's paste
/// products assumption admits it.
#[test]
fn wp5431_alias_pasting_arguments_refused() {
    Case::new("alias-pastes-args").cfg("assert((e) && (m))", "assert(e ## m)").util(
        "CHECK(p, \"p\");",
        "int pq = p; CHECK(p, q);",
    ).expect(
        &[
            "off: err ConditionalArmChangesScope R2UnstableMacro a5=None unknown=None/None at util.h:5",
            "allow: err ConditionalArmChangesScope R2UnstableMacro a5=None unknown=None/None at util.h:5",
            r#"allow+a7: ok ["A5-external-defs-neutral", "A7-paste-products"] a5=Known({"CHECK"})"#,
            "allow-target: err ConditionalArmChangesScope R2UnstableMacro a5=None unknown=None/None at util.h:5",
            "discover: err ConditionalArmChangesScope R2UnstableMacro a5=None unknown=None/None at util.h:5",
            "neutral: Unknown(TokenPaste) []",
            "neutral+a6: Unknown(TokenPaste) []",
            "neutral+allow+a6: Unknown(TokenPaste) []",
        ],
    );
}

/// A platform target pasting its argument is unstable (R2) in every pass.
#[test]
fn wp5431_target_pasting_argument_refused() {
    Case::new("target-pastes-args")
        .cfg("assert((e) && (m))", "assert(e)")
        .plat("(__ASSERT_VOID_CAST (0))", "(__ASSERT_VOID_CAST (sizeof(expr ## _t)))")
        .util("NS_BEGIN\n", "struct p_t {};\nNS_BEGIN\n")
        .arg("-DNDEBUG").expect(
        &[
            "off: err ConditionalArmChangesScope R2UnstableMacro a5=None unknown=None/None at util.h:6",
            "allow: err ConditionalArmChangesScope R2UnstableMacro a5=None unknown=None/None at util.h:6",
            "allow+a7: err ConditionalArmChangesScope R2UnstableMacro a5=None unknown=None/None at util.h:6",
            "allow-target: err ConditionalArmChangesScope R2UnstableMacro a5=None unknown=None/None at util.h:6",
            "discover: err ConditionalArmChangesScope R2UnstableMacro a5=None unknown=None/None at util.h:6",
            "neutral: Unknown(TokenPaste) []",
            "neutral+a6: Unknown(TokenPaste) []",
            "neutral+allow+a6: Unknown(TokenPaste) []",
        ],
    );
}
