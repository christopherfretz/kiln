//! `CodegenOptions::record_touched` (spec/codegen.md §11):
//! what a recording holds, and that it changes nothing that is emitted.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kiln_abi::{Arch, Target};
use kiln_ast::dump::AstNames;
use kiln_ast::{Ast, DeclId};
use kiln_codegen::{CodegenOptions, Emitted, Own, Touched, emit_recording};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, ParsedTu, parse_tu};
use kiln_sema::stack_guard::DEFAULT_STACK_SIZE;
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// The unit `src`, parsed; `None` when it has an error.
fn parse(sm: &SourceManager, src: &str, target: &Target) -> Option<ParsedTu> {
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(sm, &DiagOptions::default(), sink.clone());
    let (popts, limits) = (ParseOptions::default(), ConstexprLimits::default());
    let tu = parse_tu(sm, &interner, file, &engine, target.clone(), &popts, limits);
    sink.take().iter().all(|d| d.level < Level::Error).then_some(tu)
}

/// The text of the module of `src`, with what a recording says when `on`;
/// `None` when the unit has an error or no module.
fn emit(src: &str, opt_level: u8, on: bool) -> Option<(String, Option<Touched>)> {
    let sm = SourceManager::new();
    let target = Target::for_arch(Arch::X86_64);
    let mut tu = parse(&sm, src, &target)?;
    let opts = CodegenOptions {
        source_filename: "t.cpp".to_owned(),
        opt_level,
        record_touched: on,
        ..CodegenOptions::default()
    };
    let Emitted { module, touched, .. } =
        emit_recording(&mut tu.ast, &mut tu.oven, &target, &opts, Some(&sm));
    module.ok().map(|m| (m.to_text(), touched))
}

/// The files of the conformance corpus that look at the IR and include
/// nothing.
fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> =
        std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            files(&p, out);
        } else if p.to_string_lossy().ends_with("-ir.cpp") {
            out.push(p);
        }
    }
}

/// The IR text is the same with the recording on and off, at `-O0` and at
/// `-O2`, and every symbol is accounted for.
#[test]
fn a_recording_changes_no_byte_of_the_module() {
    let run = || {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance");
        let mut all = Vec::new();
        files(&root, &mut all);
        let mut compared = 0;
        for p in &all {
            let Ok(src) = std::fs::read_to_string(p) else { continue };
            if src.contains("#include") || src.contains("import ") {
                continue;
            }
            for level in [0, 2] {
                let Some((off, none)) = emit(&src, level, false) else { continue };
                assert_eq!(none, None);
                let (on, touched) = emit(&src, level, true).expect("a module");
                assert!(off == on, "{} at -O{level}: the module differs", p.display());
                let touched = touched.expect("a recording");
                assert!(touched.unaccounted.is_empty(), "{}: {touched:?}", p.display());
                compared += 1;
            }
        }
        assert!(compared >= 200, "{compared}");
    };
    let thread = std::thread::Builder::new().stack_size(DEFAULT_STACK_SIZE).spawn(run).unwrap();
    thread.join().unwrap();
}

/// The names in the four sets of a small unit.
#[test]
fn a_recording_has_the_four_sets() {
    let src = "struct L { int a; };\n\
               struct Unread { L l; };\n\
               struct V { virtual void m(); L l; };\n\
               void V::m() {}\n\
               void declared(int);\n\
               void unused(int);\n\
               extern int read;\n\
               extern int unread;\n\
               Unread *pointer;\n\
               int caller(L *p) { static int kept = read; declared(p->a); return kept; }\n";
    let sm = SourceManager::new();
    let target = Target::for_arch(Arch::X86_64);
    let mut tu = parse(&sm, src, &target).expect("no error");
    let opts = CodegenOptions { record_touched: true, ..CodegenOptions::default() };
    let Emitted { module, touched, .. } =
        emit_recording(&mut tu.ast, &mut tu.oven, &target, &opts, Some(&sm));
    module.expect("a module");
    let t = touched.expect("a recording");
    let printer = AstNames::for_keys(&tu.ast, &sm);
    let one = |ast: &Ast, d: DeclId| {
        assert_eq!(d, ast.first(d));
        printer.decl_key(d)
    };
    let with_reader = |set: &[(DeclId, Option<DeclId>)]| -> Vec<String> {
        let reader = |r: Option<DeclId>| r.map_or(String::new(), |r| one(&tu.ast, r));
        set.iter().map(|&(d, r)| format!("{} <- {}", one(&tu.ast, d), reader(r))).collect()
    };
    assert_eq!(
        with_reader(&t.functions),
        ["V::m() <- ", "declared(int) <- caller(L *)", "caller(L *) <- "]
    );
    assert_eq!(
        with_reader(&t.variables),
        ["read <- caller(L *)", "pointer <- pointer", "caller(L *)::kept <- caller(L *)"]
    );
    let vtables: Vec<String> = t.vtables.iter().map(|&d| one(&tu.ast, d)).collect();
    assert_eq!(vtables, ["V"]);
    // `V` holds an `L`, and nothing needs the size of `Unread`.
    let layouts: Vec<String> = t.layouts.iter().map(|&(d, _)| one(&tu.ast, d)).collect();
    assert_eq!(layouts, ["L", "V"]);
    assert!(t.own.contains_key(&Own::Vtable) && t.own.contains_key(&Own::TypeInformation));
    assert!(t.unaccounted.is_empty() && t.deferred_specs.is_empty(), "{t:?}");
}

/// The classes whose layout a unit's code needs, with `struct R` in it.
fn layouts(src: &str) -> Vec<String> {
    let sm = SourceManager::new();
    let target = Target::for_arch(Arch::X86_64);
    let src = format!("struct R {{ long long q, r; }};\n{src}");
    let mut tu = parse(&sm, &src, &target).expect("no error");
    let opts = CodegenOptions { record_touched: true, ..CodegenOptions::default() };
    let got = emit_recording(&mut tu.ast, &mut tu.oven, &target, &opts, Some(&sm));
    let printer = AstNames::for_keys(&tu.ast, &sm);
    got.touched.expect("a recording").layouts.iter().map(|&(d, _)| printer.decl_key(d)).collect()
}

/// A class that a folded expression measures counts for the code that asks
/// for the value, also when semantic analysis laid the class out before.
#[test]
fn a_layout_read_by_a_fold_counts_where_the_fold_is_used() {
    let size = "inline unsigned long f() { return sizeof(R); }\n";
    assert!(layouts(&format!("{size}int g() {{ return 0; }}")).is_empty());
    assert_eq!(layouts(&format!("{size}unsigned long g() {{ return f(); }}")), ["R"]);
    let known = "static_assert(sizeof(R) == 16);\n";
    assert!(layouts(&format!("{known}{size}int g() {{ return 0; }}")).is_empty());
    assert_eq!(layouts(&format!("{known}{size}unsigned long g() {{ return f(); }}")), ["R"]);
    assert_eq!(layouts(&format!("{known}unsigned long g() {{ return sizeof(R[2]); }}")), ["R"]);
    // Semantic analysis has the value of a constant initializer: no layout
    // is read for it here.
    assert!(layouts(&format!("{known}unsigned long v = sizeof(R[2]);")).is_empty());
}

/// The pre-pass keeps the alignment of a declaration. The class it was read
/// from counts for each fold that asks for it, not only for the first, which
/// here is that of a function without code.
#[test]
fn an_alignment_read_by_a_second_fold_counts() {
    for of in ["__alignof__(r)", "__alignof__(r.r)", "__alignof__(a)", "alignof(r)"] {
        let unit = |used: &str| {
            layouts(&format!(
                "extern R r; extern R a[2];\n\
                 inline unsigned long unused() {{ return {of}; }}\n\
                 unsigned long used() {{ return {used}; }}"
            ))
        };
        assert_eq!(unit(of), ["R"], "{of}");
        assert!(unit("0").is_empty(), "{of}");
    }
}

/// The signature of a comparison that is defaulted outside its class is
/// formed while its exception specification is deferred.
#[test]
fn a_deferred_exception_specification_is_recorded() {
    let deferred = |src: &str| {
        let sm = SourceManager::new();
        let target = Target::for_arch(Arch::X86_64);
        let mut tu = parse(&sm, src, &target).expect("no error");
        let opts = CodegenOptions { record_touched: true, ..CodegenOptions::default() };
        let got = emit_recording(&mut tu.ast, &mut tu.oven, &target, &opts, Some(&sm));
        let printer = AstNames::for_keys(&tu.ast, &sm);
        let specs = got.touched.expect("a recording").deferred_specs;
        specs.iter().map(|&d| printer.decl_key(d)).collect::<Vec<_>>()
    };
    let outside = "struct N { int m; bool operator==(const N &) const; };\n\
                   bool N::operator==(const N &) const = default;\n\
                   int main() { return N{} == N{}; }\n";
    assert_eq!(deferred(outside), ["N::operator==(const N &) const"]);
    let inside = "struct N { int m; bool operator==(const N &) const = default; };\n\
                  int main() { return N{} == N{}; }\n";
    assert!(deferred(inside).is_empty());
}

/// The printer of names finds the member of a subobject by its offset, and
/// the types of the members of a value; the mangled name has both.
#[test]
fn a_layout_read_by_a_name_counts() {
    let unit = |param: &str, arg: &str| {
        layouts(&format!(
            "struct S {{ int a, b; }}; extern S s; extern int i;\n\
             template <{param}> int f() {{ return 1; }}\n\
             int g() {{ return f<{arg}>(); }}"
        ))
    };
    assert!(unit("int *P", "&i").is_empty());
    assert_eq!(unit("int *P", "&s.b"), ["S"]);
    assert_eq!(unit("S V", "S{1, 2}"), ["S"]);
}

/// Simulate a missed use by putting the declaration of a called function
/// in the final skipped set. Even repeated calls give just one error.
#[test]
fn a_skipped_default_check_cannot_become_an_undefined_symbol() {
    missed_use("void g() { check(); check(); }", None);
    // The call is absent from the IR. The caller's symbol alone is enough.
    missed_use("void g() { if (false) check(); }", Some("g()"));
    // A destructor is emitted through the structor table.
    missed_use("struct S { ~S(); }; void h() { S s; }", Some("S::~S()"));
    // Both the caller and the check get symbols. Diagnose the check once.
    missed_use("void g() { check(); }", Some("g()"));
}

fn missed_use(source: &str, caller: Option<&str>) {
    let sm = SourceManager::new();
    let target = Target::for_arch(Arch::X86_64);
    let mut tu = parse(&sm, &format!("void check(); {source}"), &target).unwrap();
    let names = AstNames::for_keys(&tu.ast, &sm);
    let lookup = |key: &str| {
        tu.ast
            .decls
            .ids()
            .find(|&d| tu.ast.decls.get(d).kind().is_function() && names.decl_key(d) == key)
            .unwrap_or_else(|| panic!("missing {key} in {source}"))
    };
    let check = lookup("check()");
    let referrers = caller.map(lookup).into_iter().collect();
    let at = tu.ast.decls.get(check).loc();
    let skipped =
        kiln_ast::templates::SkippedCheck { at, ty: "'B'".into(), request: at, referrers };
    tu.ast.templates.set_skipped_checks([(check, skipped)].into_iter().collect());
    let out =
        emit_recording(&mut tu.ast, &mut tu.oven, &target, &CodegenOptions::default(), Some(&sm));
    assert_eq!(out.diags.len(), 1);
    let error = out.diags.into_iter().next().unwrap();
    assert_eq!(error.message(), "invalid application of 'sizeof' to an incomplete type 'B'");
    let notes = error.into_notes();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].message(), "implicit instantiation first required here");
}
