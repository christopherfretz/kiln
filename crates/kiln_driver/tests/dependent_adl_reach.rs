//! The keys-only ADL reach of dependent callee and operator patterns.
//! [basic.lookup.argdep], [temp.dep.candidate] (spec/ast.md §18.12.8).
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::written_refs::{AdlReach, LookupMark};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_lex::{Interner, Std};
use kiln_parse::{ConstexprLimits, ParseOptions};
use kiln_pp::{PpOptions, Preprocessor};
use kiln_sema::target::Target;
use kiln_source::{SourceManager, WorkDir};

const SOURCE: &str = "namespace storage { struct Base {}; }
namespace endian {
    struct Order {};
    struct Later;
    template<class T, unsigned Align> T read(const void*, Order);
    template<class T> int take(Later*);
}
using endian::read;
using endian::take;

template<class I> I&& declval();
template<class T> T defaulted(int = 0);
template<class T> T listed(const int (&)[1][1]);
template<class... Ts> int pack(Ts...);

template<class Iters> auto no_args() -> decltype(declval<Iters>()); // no_args
template<class T, unsigned A> void calls(const void* memory, endian::Order order, T t) {
    (void)read<T, A>(memory, order); // fixed
    endian::Later* later = nullptr;
    (void)take<T>(later); // incomplete
    (void)read<T, A>(t, order); // dependent
    (void)(read<T, A>)(t, order); // parenthesized
    (void)endian::read<T, A>(t, order); // qualified
    (void)defaulted<T>(); // default_only
    (void)&defaulted<T>; // address
    (void)listed<T>({{1}}); // fixed_braces
    (void)listed<T>({{t}}); // dependent_braces
    (void)(t + t); // operator
}
namespace endian { struct Later : storage::Base {}; }
template<class... Args> void expanded(Args... args) {
    (void)pack(args...); // pack
    (void)pack(sizeof(Args)...); // fixed_type_pack
}
template<class T> struct Current {
    T member;
    T member_call(T);
    void call() {
        (void)pack(this); // this_argument
        (void)pack(member); // member_argument
        (void)this->member_call(member); // resolved_member
    }
};
template<class T> void call_through_dependent_object(T t) {
    (void)t.lookup(); // member_callee
}
";

fn check_reach(ast: &Ast, sm: &SourceManager, keys: bool, imported: bool) {
    const EXPECTED: [(&str, &str, AdlReach); 16] = [
        ("no_args", "declval", AdlReach::None),
        ("fixed", "read", AdlReach::Fixed),
        ("incomplete", "take", AdlReach::Fixed),
        ("dependent", "read", AdlReach::Dependent),
        ("parenthesized", "read", AdlReach::None),
        ("qualified", "read", AdlReach::None),
        ("default_only", "defaulted", AdlReach::None),
        ("address", "defaulted", AdlReach::None),
        ("fixed_braces", "listed", AdlReach::Fixed),
        ("dependent_braces", "listed", AdlReach::Dependent),
        ("operator", "+", AdlReach::Dependent),
        ("pack", "pack", AdlReach::Dependent),
        ("fixed_type_pack", "pack", AdlReach::Dependent),
        ("this_argument", "pack", AdlReach::Dependent),
        ("member_argument", "pack", AdlReach::Dependent),
        ("member_callee", "lookup", AdlReach::None),
    ];
    let refs = &ast.written_refs;
    for (label, spelling, reach) in EXPECTED {
        let mut matching = refs.iter().filter(|(_, entry)| {
            sm.span_text(entry.range) == Some(spelling)
                && sm.line_col(entry.range.lo).is_some_and(|lc| {
                    sm.line_text(lc.file, lc.line)
                        .and_then(|line| line.rsplit_once("// "))
                        .is_some_and(|(_, marker)| marker == label)
                })
        });
        let (id, entry) = matching.next().unwrap_or_else(|| panic!("{label} has no written row"));
        assert!(matching.next().is_none(), "multiple rows for {label}");
        assert_eq!(entry.adl_reach(), keys.then_some(reach), "{label}");
        if imported {
            assert_eq!(refs.mark_of(id), LookupMark::Imported, "{label}");
        }
        if label == "address" {
            assert_eq!(entry.held_by_mangled_type(), None);
        }
        if matches!(label, "fixed" | "incomplete" | "no_args") {
            // The definition lookup still records its syntactic ADL gate.
            let set = refs.found_at_definition(id).expect("definition lookup");
            assert!(set.adl(), "{label}");
        }
    }
}

fn kiln(dir: &Path, compat: &str, flags: &[&str]) -> String {
    let exe = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let out = Command::new(exe)
        .args(["-std=c++20", compat])
        .args(flags)
        .current_dir(dir)
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .expect("kiln++");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{flags:?}\n{err}");
    err.into_owned()
}

fn check_front_end(dir: &Path, compat: &str, flags: &[&str], keys: bool, imported: bool) {
    let mut opts = FrontEndOptions::default();
    opts.working_directory = Some(dir.to_owned());
    opts.written_refs = true;
    opts.written_ref_keys = keys;
    opts.written_ref_marks = imported;
    let args = ["-std=c++20", compat, "-fsyntax-only"]
        .into_iter()
        .chain(flags.iter().copied())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let result = run_front_end("kiln++", &args, opts, |fe| {
        if fe.diags.error_count() == 0 {
            check_reach(fe.ast, fe.sm, keys, imported);
        }
    })
    .unwrap();
    assert_eq!(result.errors, 0, "{:#?}", result.diagnostics);
    assert!(result.value.is_some(), "no front end ran");
}

#[test]
fn dependent_adl_reach_matches_both_compat_modes() {
    let dir = scratch::scratch("dependent-adl-reach");
    std::fs::write(dir.join("calls.cpp"), SOURCE).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        check_front_end(&dir, compat, &["calls.cpp"], true, false);
        check_front_end(&dir, compat, &["calls.cpp"], false, false);
    }
}

fn check_pch_rows(dir: &Path, pch: &[u8], clang_compat: u32, keys: bool) {
    let layout = kiln_driver::pch_fuzz::layout(pch).expect("pch layout");
    let section = &pch[layout.snapshot().expect("snapshot section")];
    let roots_start =
        kiln_driver::pch_fuzz::lookup_log_range(section).expect("lookup log range").end;
    let mut reader = kiln_snap::Reader::new(&section[roots_start..]);
    let sm: SourceManager = reader.get().expect("SourceManager");
    sm.set_work_dir(WorkDir::at(dir).unwrap());
    let interner: Arc<Interner> = reader.get().expect("Interner");
    let mut engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    engine.snap_restore(&mut reader).expect("DiagEngine");
    let mut pp = Preprocessor::new(&sm, &engine, &interner, PpOptions::new(Std::Cxx20));
    pp.snap_restore(&mut reader).expect("Preprocessor");
    let opts = ParseOptions {
        std: Std::Cxx20,
        written_refs: true,
        written_ref_keys: keys,
        clang_compat,
        ..ParseOptions::default()
    };
    let target = Target::from_triple(kiln_driver::toolchain::Target::host().triple).unwrap();
    let mut sema = kiln_parse::new_sema(
        Arc::clone(&interner),
        &engine,
        target.clone(),
        &opts,
        ConstexprLimits::default(),
    );
    sema.snap_restore(&mut reader).expect("Sema");
    pp.snap_restore_record(&mut reader).expect("PpRecord");
    let next = sm.add_virtual("verify-pch.cpp", "int after_pch;\n".to_owned()).unwrap();
    pp.enter_next_main_file(next).expect("enter main");
    let (tu, _) = kiln_parse::continue_preprocessed(sema, pp, &target, &opts);
    assert_eq!(engine.error_count(), 0);
    check_reach(&tu.ast, &sm, keys, false);
}

#[test]
fn native_pch_keeps_dependent_adl_reach() {
    let dir = scratch::scratch("dependent-adl-reach-pch");
    std::fs::write(dir.join("calls.h"), SOURCE).unwrap();
    std::fs::write(dir.join("use.cpp"), "int use;\n").unwrap();
    for clang_compat in [19, 22] {
        let compat = format!("-fclang-compat={clang_compat}");
        kiln(
            &dir,
            &compat,
            &[
                "-fkiln-written-ref-keys",
                "-fkiln-pch-snapshot",
                "-x",
                "c++-header",
                "calls.h",
                "-o",
                "calls.pch",
            ],
        );
        let err = kiln(
            &dir,
            &compat,
            &[
                "-fkiln-written-ref-keys",
                "-fkiln-pch-snapshot=load",
                "-include-pch",
                "calls.pch",
                "-fsyntax-only",
                "use.cpp",
            ],
        );
        assert!(err.contains("snapshot-timing: restore"), "{err}");
        let pch = std::fs::read(dir.join("calls.pch")).unwrap();
        check_pch_rows(&dir, &pch, clang_compat, true);
        check_pch_rows(&dir, &pch, clang_compat, false);
    }
}

#[test]
fn native_module_image_keeps_dependent_adl_reach() {
    let dir = scratch::scratch("dependent-adl-reach-bmi");
    // The declaration image carries the call in a body; this permits
    // inspection of its pattern node after import.
    let body = SOURCE.replace(
        "auto no_args() -> decltype(declval<Iters>());",
        "void no_args() { (void)declval<Iters>(); }",
    );
    std::fs::write(dir.join("calls.cppm"), format!("export module calls;\nexport {{\n{body}}}\n"))
        .unwrap();
    std::fs::write(dir.join("use.cpp"), "import calls;\n").unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let err = kiln(
            &dir,
            compat,
            &[
                "-v",
                "-fkiln-written-ref-keys",
                "-fkiln-written-ref-marks",
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                "calls.cppm",
                "-o",
                "calls.pcm",
            ],
        );
        assert!(err.contains("with a declaration image of "), "{err}");
        let flags = ["-fkiln-bmi-image", "-fmodule-file=calls=calls.pcm", "use.cpp"];
        check_front_end(&dir, compat, &flags, true, true);
        check_front_end(&dir, compat, &flags, false, true);
    }
}
