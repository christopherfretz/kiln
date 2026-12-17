//! WP-5420 §2: the `UnknownText` witness census over six namespace roots of
//! an unedited `llvmorg-19.1.7` tree and its `CMake` build (aarch64 host).
//! Every wrap cut between direct members of each root block (see
//! `member_cuts`) is asked TU-wide and relative to the root, under policies `off` and `max` (A5 and
//! A7 discover-all, A6 on), and TU-wide under A8 (`ScopeClaim::ObservedUnit`).
//! `WP5420_SCOPE=structure` records structure only; `WP5420_ONLY=<text>`
//! keeps the roots whose header contains the text.
//! ```sh
//! KILN_RESOURCE_DIR="$PWD/resource" LLVM_PROJECT=/path/to/llvm-project LLVM_BUILD=/path/to/build \
//!   cargo test -p kiln_driver --lib wp5420_census -- --ignored --nocapture
//! ```

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_source::FileId;

use super::PpRecordScope;
use crate::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use crate::placement::{PlacementOptions, PlacementReason, placement_hazards_in};

/// `(header under llvm/include/, byte of the root's `namespace`, unit)`.
const ROOTS: [(&str, u32, &str); 6] = [
    ("llvm/ADT/ADL.h", 480, "unittests/Support/CommandLineTest.cpp"),
    ("llvm/Support/CommandLine.h", 1503, "unittests/Support/CommandLineTest.cpp"),
    ("llvm/Support/MathExtras.h", 774, "unittests/Support/MathExtrasTest.cpp"),
    ("llvm/Support/YAMLTraits.h", 1080, "unittests/Support/YAMLIOTest.cpp"),
    ("llvm/IR/IntrinsicInst.h", 1499, "lib/IR/IntrinsicInst.cpp"),
    ("llvm/InitializePasses.h", 630, "lib/IR/IRPrintingPasses.cpp"),
];

fn policies() -> Vec<(&'static str, bool, PlacementOptions)> {
    let max = PlacementOptions::with_a5_discover_all()
        .with_a6_observed_configurations(true)
        .with_a7_discover_all();
    vec![
        ("tu-off", true, PlacementOptions::off()),
        ("tu-max", true, max.clone()),
        ("in-off", false, PlacementOptions::off()),
        ("in-max", false, max),
        ("tu-a8", true, PlacementOptions::off().with_observed_unit_scope()),
    ]
}

fn header_file(fe: &FrontEnd<'_, '_>, header: &str) -> Option<FileId> {
    let suffix = format!("include/{header}");
    fe.sm.file_ids().find(|&f| fe.sm.file_name(f).ends_with(&suffix))
}

fn root_opening(fe: &FrontEnd<'_, '_>, file: FileId, byte: u32) -> Option<DeclId> {
    let ast = fe.ast;
    ast.decls.ids().find(|&d| {
        ast.decls.get(d).kind() == DeclKind::Namespace
            && ast
                .namespace_def(d)
                .and_then(|def| fe.sm.offset_of(def.namespace_kw))
                .is_some_and(|(f, o)| f == file && o == byte)
    })
}

/// The cuts of a wrap between direct members of `opening`, by kind: the
/// start of each member not inside another one (`start`), its end (`end`),
/// the start of the next line after its end when only blanks and a line
/// comment follow it (`eol`), and the root's closing brace (`close`).
fn member_cuts(
    fe: &FrontEnd<'_, '_>,
    file: FileId,
    opening: DeclId,
) -> Vec<(&'static str, Vec<u32>)> {
    let ast = fe.ast;
    let sm = fe.sm;
    let edge = |at: kiln_source::Loc, end: bool| {
        let at = if at.is_macro() {
            let span = sm.expansion_span(at);
            if end { span.hi } else { span.lo }
        } else {
            at
        };
        sm.offset_of(at)
    };
    let mut spans: Vec<(u32, u32)> = ast
        .decls
        .members(opening)
        .filter_map(|d| {
            let ext = ast.decl_extents.get(d)?;
            let lo = edge(ext.full.lo, false)?;
            let hi = edge(ext.full.hi, true)?;
            (lo.0 == file && hi.0 == file).then_some((lo.1, hi.1))
        })
        .collect();
    spans.sort_unstable();
    spans.dedup();
    let outermost: Vec<(u32, u32)> = spans
        .iter()
        .copied()
        .filter(|&(lo, hi)| !spans.iter().any(|&(a, b)| (a < lo && lo < b) || (a == lo && hi < b)))
        .collect();
    let text = sm.text(file).as_bytes();
    let eol = |hi: u32| {
        let mut i = hi as usize;
        while matches!(text.get(i), Some(b' ' | b'\t')) {
            i += 1;
        }
        if text.get(i..i + 2) == Some(b"//") {
            while text.get(i).is_some_and(|&b| b != b'\n') {
                i += 1;
            }
        }
        (text.get(i) == Some(&b'\n')).then(|| u32::try_from(i + 1).unwrap())
    };
    let mut starts: Vec<u32> = outermost.iter().map(|&(lo, _)| lo).collect();
    let mut ends: Vec<u32> = outermost.iter().map(|&(_, hi)| hi).collect();
    let mut eols: Vec<u32> = outermost.iter().filter_map(|&(_, hi)| eol(hi)).collect();
    for v in [&mut starts, &mut ends, &mut eols] {
        v.dedup();
    }
    let close = ast
        .decl_extents
        .get(opening)
        .filter(|ext| ext.body.is_valid())
        .and_then(|ext| sm.offset_of(ext.body.hi))
        .filter(|&(f, o)| f == file && o > 0)
        .map(|(_, o)| vec![o - 1])
        .unwrap_or_default();
    vec![("start", starts), ("end", ends), ("eol", eols), ("close", close)]
}

#[derive(Default)]
struct Tally {
    verdicts: BTreeMap<String, usize>,
    /// Class of the verdict's witness -> (count, first `site spelling`).
    witness: BTreeMap<String, (usize, String)>,
    /// Class of every blocking `UnknownText` hazard, one per distinct site.
    blocking: BTreeMap<String, (usize, String)>,
    seen_sites: std::collections::BTreeSet<String>,
}

fn census(fe: &FrontEnd<'_, '_>, header: &str, byte: u32) -> String {
    let mut out = String::new();
    let Some(file) = header_file(fe, header) else {
        return format!("WP5420 {header}:{byte} NOT-IN-UNIT\n");
    };
    let Some(opening) = root_opening(fe, file, byte) else {
        return format!("WP5420 {header}:{byte} NO-OPENING\n");
    };
    for (kind, cuts) in member_cuts(fe, file, opening) {
        let _ = writeln!(out, "WP5420 {header}:{byte} {kind} cuts={} {:?}", cuts.len(), cuts);
        census_kind(fe, file, opening, header, byte, kind, &cuts, &mut out);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn census_kind(
    fe: &FrontEnd<'_, '_>,
    file: FileId,
    opening: DeclId,
    header: &str,
    byte: u32,
    kind: &str,
    cuts: &[u32],
    out: &mut String,
) {
    let sm = fe.sm;
    let pp = fe.pp.record().expect("record");
    for (policy, tu, opts) in policies() {
        let label = format!("{policy}/{kind}");
        let mut t = Tally::default();
        for &cut in cuts {
            let outer = if tu { fe.ast.tu } else { opening };
            let report = placement_hazards_in(fe.ast, sm, pp, file, cut, outer, &opts);
            let verdict = match &report.verdict {
                Ok(_) => "Ok".to_owned(),
                Err(PlacementReason::ConditionalArmChangesScope { .. }) => {
                    "ConditionalArmChangesScope".to_owned()
                }
                Err(PlacementReason::ConditionalEntry { .. }) => "ConditionalEntry".to_owned(),
                Err(r) => format!("{r:?}"),
            };
            *t.verdicts.entry(verdict).or_default() += 1;
            if report.verdict == Err(PlacementReason::UnknownText) {
                let w = report.unknown_text_witness().expect("every UnknownText has a witness");
                let site = w.token.as_ref().map_or_else(
                    || format!("cut {cut} gap {:?}", w.gap.as_ref().map(|g| g.byte_range)),
                    |tok| {
                        format!(
                            "{}:{} {:?} (cut {cut})",
                            tok.site.file.rsplit("include/").next().unwrap_or(&tok.site.file),
                            tok.site.byte_range.0,
                            tok.spelling
                        )
                    },
                );
                let key = format!("{} [{}]", w.class, w.rule);
                t.witness.entry(key).or_insert((0, site)).0 += 1;
            }
            for h in report.blocking_hazards() {
                if h.reason != PlacementReason::UnknownText {
                    continue;
                }
                let w = h.unknown_text.as_ref().expect("every UnknownText hazard has a witness");
                let site = w.token.as_ref().map_or_else(
                    || h.raising_site.as_ref().map_or_else(|| "-".to_owned(), ToString::to_string),
                    |tok| {
                        format!(
                            "{}:{} {:?}",
                            tok.site.file.rsplit("include/").next().unwrap_or(&tok.site.file),
                            tok.site.byte_range.0,
                            tok.spelling
                        )
                    },
                );
                let key = format!("{} [{}]", w.class, w.rule);
                if t.seen_sites.insert(format!("{key} {site}")) {
                    t.blocking.entry(key).or_insert((0, site)).0 += 1;
                }
            }
        }
        let _ = writeln!(*out, "WP5420 {header}:{byte} {label} verdicts {:?}", t.verdicts);
        for (class, (n, site)) in &t.witness {
            let _ = writeln!(
                *out,
                "WP5420 {header}:{byte} {label} verdict-witness {class} n={n} first={site}"
            );
        }
        for (class, (n, site)) in &t.blocking {
            let _ = writeln!(
                *out,
                "WP5420 {header}:{byte} {label} blocking-sites {class} n={n} first={site}"
            );
        }
    }
}

#[test]
#[ignore = "requires LLVM_PROJECT and LLVM_BUILD for LLVM 19.1.7"]
fn wp5420_census() {
    let project = PathBuf::from(std::env::var_os("LLVM_PROJECT").expect("LLVM_PROJECT"));
    let build = PathBuf::from(std::env::var_os("LLVM_BUILD").expect("LLVM_BUILD"));
    let only = std::env::var("WP5420_ONLY").ok();
    let scope = if std::env::var("WP5420_SCOPE").is_ok_and(|s| s == "structure") {
        PpRecordScope::Structure
    } else {
        PpRecordScope::Full
    };
    let mut units: BTreeMap<&str, Vec<(&str, u32)>> = BTreeMap::new();
    for (header, byte, unit) in ROOTS {
        if only.as_deref().is_none_or(|o| header.contains(o)) {
            units.entry(unit).or_default().push((header, byte));
        }
    }
    for (unit, roots) in units {
        let dir = unit.rsplit_once('/').map_or("", |(d, _)| d);
        let mut args: Vec<String> = [
            "-std=c++17",
            "-fsyntax-only",
            "-fclang-compat=19",
            "-DGTEST_HAS_RTTI=0",
            "-D_GNU_SOURCE",
            "-D__STDC_CONSTANT_MACROS",
            "-D__STDC_FORMAT_MACROS",
            "-D__STDC_LIMIT_MACROS",
            "-DNDEBUG",
            "-fno-exceptions",
            "-fno-rtti",
        ]
        .map(String::from)
        .to_vec();
        args.push(format!("-I{}/{dir}", build.display()));
        args.push(format!("-I{}/llvm/{dir}", project.display()));
        args.push(format!("-I{}/include", build.display()));
        args.push(format!("-I{}/llvm/include", project.display()));
        args.push(format!("-I{}/third-party/unittest/googletest/include", project.display()));
        args.push(format!("-I{}/third-party/unittest/googlemock/include", project.display()));
        args.push(format!("{}/llvm/{unit}", project.display()));
        let opts = FrontEndOptions {
            pp_record: true,
            pp_record_scope: scope,
            pp_record_resolve_skipped: true,
            decl_extents: true,
            ..FrontEndOptions::default()
        };
        let report = run_front_end("kiln++", &args, opts, |fe| {
            roots.iter().map(|&(h, b)| census(fe, h, b)).collect::<String>()
        })
        .unwrap();
        eprintln!(
            "WP5420 unit {unit} scope={scope:?} errors={} driver_errors={} first_error={:?}",
            report.errors, report.driver_errors, report.first_error
        );
        eprint!("{}", report.value.unwrap_or_default());
    }
}
