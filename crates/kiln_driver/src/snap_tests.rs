//! Whole-pipeline snapshot tests of the AST (spec/ast.md "Snapshots",
//! spec/snap.md; WP-1380).
//!
//! A prefix of the `bench/pch` header sets (spec/bench.md "The pch
//! group") is compiled with `-fsyntax-only` through [`crate::run_as`];
//! [`observe`], called by the syntax job at the end of the translation
//! unit, takes the finished [`Ast`], encodes it, decodes it, and checks
//! that the restored AST is the original: the same `-fdump-ast` text (ids,
//! locations, canonical types, implicit declarations, all files), the same
//! canonical encoding, and the same answers from the hash-consing tables
//! for existing and for new content.
//!
//! The `mid` and `<meta>` prefixes run with the unit tests. The `gnu`
//! (`<bits/stdc++.h>`) and `lcx` (libc++) prefixes take minutes in a debug
//! build and are `#[ignore]`d; run them, with the timing and size report,
//! in release:
//!
//! ```text
//! KILN_SNAP_REPORT=1 cargo test --release -p kiln_driver --lib \
//!     snap_tests -- --ignored --include-ignored --nocapture --test-threads=1
//! ```
//!
//! `KILN_SNAP_OUT=<dir>` also writes each snapshot to `<dir>/<case>.snap`;
//! `KILN_SNAP_DECODE=<file> cargo test --release -p kiln_driver --lib
//! snap_tests::decode_file -- --ignored --nocapture` decodes one and
//! prints the peak RSS of the process.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::hash::Hasher;
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

use kiln_ast::Ast;
use kiln_ast::dump::{DumpOptions, dump};
use kiln_ast::ids::{ArgListId, TypeId};
use kiln_source::fx::FxHasher;
use kiln_source::{FileId, SourceManager};

mod decl_used;
mod partial_arg_ranges;
mod using_directive_openings;
mod written_declared;

/// What a test does with the AST at the end of its translation unit.
type Check = Box<dyn FnOnce(&mut Ast, &SourceManager, Option<FileId>)>;
type PpCheck = Box<dyn FnOnce(&Ast, &SourceManager, Option<&kiln_pp::PpRecord>)>;

thread_local! {
    static OBSERVER: RefCell<Option<Check>> = const { RefCell::new(None) };
    static PP_OBSERVER: RefCell<Option<PpCheck>> = const { RefCell::new(None) };
}

/// The syntax job's end-of-unit hook (test builds only): hands the AST to
/// the current test's check, if one is installed on this thread.
pub(crate) fn observe(mut ast: Ast, sm: &SourceManager, main: Option<FileId>) -> Ast {
    if let Some(check) = OBSERVER.with(|o| o.borrow_mut().take()) {
        check(&mut ast, sm, main);
    }
    ast
}

/// Observes the same unit while its preprocessing record is still live.
pub(crate) fn observe_pp(ast: &Ast, sm: &SourceManager, record: Option<&kiln_pp::PpRecord>) {
    if let Some(check) = PP_OBSERVER.with(|o| o.borrow_mut().take()) {
        check(ast, sm, record);
    }
}

/// The repository root.
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A writer that keeps only a length and a hash of what it is given.
struct Digest {
    len: u64,
    hash: FxHasher,
}

impl Write for Digest {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.len += buf.len() as u64;
        self.hash.write(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The length and hash of `-fdump-ast=ids,locs,canonical,implicit,all-files`.
fn dump_digest(ast: &Ast, sm: &SourceManager, main: Option<FileId>) -> (u64, u64) {
    let opts = DumpOptions {
        ids: true,
        locs: true,
        canonical_types: true,
        implicit: true,
        all_files: true,
        sources: Some(sm),
        main_file: main,
        ..DumpOptions::default()
    };
    let mut d = Digest { len: 0, hash: FxHasher::default() };
    dump(ast, &opts, &mut d).expect("dump");
    (d.len, d.hash.finish())
}

/// The peak resident set of this process, in KiB (`VmHWM`).
fn peak_rss_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("VmHWM:"))
                .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
        })
        .unwrap_or(0)
}

/// The load average, for the timing report.
fn load() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .map(|s| s.split_whitespace().take(3).collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

/// Bytes of each top-level table of `ast`, largest first.
fn table_sizes(ast: &Ast) -> Vec<(&'static str, usize)> {
    use kiln_snap::to_bytes as b;
    let mut v = vec![
        ("types", b(&ast.types).len()),
        ("decls", b(&ast.decls).len()),
        ("exprs", b(&ast.exprs).len()),
        ("stmts", b(&ast.stmts).len()),
        ("attrs", b(&ast.attrs).len()),
        ("annots", b(&ast.annots).len()),
        ("lists", b(&ast.lists).len()),
        ("strings", b(&ast.strings).len()),
        ("names", b(&ast.names).len()),
        ("lookup", b(&ast.lookup).len()),
        ("redecls", b(&ast.redecls).len()),
        ("templates", b(&ast.templates).len()),
        ("consts", b(&ast.consts).len()),
        ("reflections", b(&ast.reflections).len()),
        ("layouts", b(&ast.layouts).len()),
        ("virtuals", b(&ast.virtuals).len()),
        ("vtables", b(&ast.vtables).len()),
        ("modules", b(&ast.modules).len()),
        ("contract_sites", b(&ast.contract_sites).len()),
        ("decl_extents", b(&ast.decl_extents).len()),
        ("clause_extents", b(&ast.clause_extents).len()),
    ];
    v.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
    v
}

/// The round trip and its checks (see the module docs).
#[allow(clippy::too_many_lines, reason = "one check after another, in order")]
fn check_round_trip(case: &str, orig: &mut Ast, sm: &SourceManager, main: Option<FileId>) {
    let report = std::env::var_os("KILN_SNAP_REPORT").is_some();
    let t = Instant::now();
    let bytes = kiln_snap::to_bytes(&*orig);
    let encode = t.elapsed();
    let t = Instant::now();
    let mut restored: Ast = match kiln_snap::from_bytes(&bytes) {
        Ok(a) => a,
        Err(e) => panic!("{case}: decoding the snapshot failed: {e}"),
    };
    let decode = t.elapsed();
    if report {
        let mut sizes = String::new();
        for (name, n) in table_sizes(orig).into_iter().take(10) {
            let _ = write!(sizes, " {name}={n}");
        }
        eprintln!(
            "snap {case}: {} bytes; encode {:.1} ms, decode {:.1} ms (load {}); largest:{sizes}",
            bytes.len(),
            encode.as_secs_f64() * 1e3,
            decode.as_secs_f64() * 1e3,
            load(),
        );
    }
    if let Some(dir) = std::env::var_os("KILN_SNAP_OUT") {
        let path = PathBuf::from(dir).join(format!("{case}.snap"));
        std::fs::write(&path, &bytes).expect("write the snapshot");
    }
    // (a) The dump.
    assert_eq!(dump_digest(orig, sm, main), dump_digest(&restored, sm, main), "{case}: dump");
    // The declaration extents (spec/ast.md §19.6): every row, and the
    // sharing of a template's with its pattern's.
    assert_eq!(orig.decl_extents.is_on(), restored.decl_extents.is_on(), "{case}: extents on");
    if case.starts_with("extents") {
        assert!(orig.decl_extents.len() > 10, "{case}: the table recorded nothing");
    }
    assert_eq!(orig.decl_extents.len(), restored.decl_extents.len(), "{case}: extent rows");
    assert!(orig.decl_extents.iter().eq(restored.decl_extents.iter()), "{case}: extents");
    assert!(
        orig.namespace_defs().eq(restored.namespace_defs()),
        "{case}: namespace_defs round trip"
    );
    restored
        .decl_extents
        .verify_namespace_defs(&restored)
        .unwrap_or_else(|e| panic!("{case}: restored namespace_defs invariant: {e}"));
    assert_eq!(
        orig.decl_extents.dump(orig, sm, main),
        restored.decl_extents.dump(&restored, sm, main),
        "{case}: extent dump"
    );
    assert_eq!(
        orig.clause_extents.is_on(),
        restored.clause_extents.is_on(),
        "{case}: clause_extents on"
    );
    assert_eq!(
        orig.clause_extents.mem_init_entries(),
        restored.clause_extents.mem_init_entries(),
        "{case}: clause mem_inits"
    );
    assert_eq!(
        orig.clause_extents.base_entries(),
        restored.clause_extents.base_entries(),
        "{case}: clause bases"
    );
    assert_eq!(
        orig.clause_extents.template_arg_lists(),
        restored.clause_extents.template_arg_lists(),
        "{case}: clause targs"
    );
    assert_eq!(
        orig.clause_extents.lambda_entries(),
        restored.clause_extents.lambda_entries(),
        "{case}: clause lambdas"
    );
    assert_eq!(
        orig.clause_extents.attr_specifiers(),
        restored.clause_extents.attr_specifiers(),
        "{case}: clause attrs"
    );
    // The resolved `offsetof` designators (WP-2360), which the dump
    // does not show.
    let designators = |a: &Ast| {
        let mut v: Vec<_> = a
            .exprs
            .cold
            .offsetof_designator
            .iter()
            .map(|(e, (t, n))| (e.index(), *t, n.to_vec()))
            .collect();
        v.sort_by_key(|r| r.0);
        v
    };
    let rows = designators(orig);
    if case == "offsetof" {
        assert_eq!(rows.len(), 4, "{case}: offsetof designator rows");
    }
    assert!(rows == designators(&restored), "{case}: offsetof designators");
    // (b) The canonical encoding.
    let canon = kiln_snap::to_bytes_canonical(&*orig);
    assert!(canon == kiln_snap::to_bytes_canonical(&restored), "{case}: canonical bytes");
    // (c) Interning existing content gives the old ids: every type node's
    // key, every argument list, every constant, every string literal.
    let n_types = orig.types.len() as u32 + 1;
    for i in 1..n_types {
        let t = TypeId::new(i);
        assert_eq!(orig.types.interned_as(t), restored.types.interned_as(t), "{case}: type {i}");
    }
    let n_lists = orig.types.arg_list_count() as u32;
    assert_eq!(n_lists, restored.types.arg_list_count() as u32);
    for i in 1..n_lists {
        let l = ArgListId::new(i);
        let args = orig.types.args(l).to_vec();
        let (a, b) = (orig.types.arg_list(&args), restored.types.arg_list(&args));
        assert_eq!((a, b), (a, a), "{case}: argument list {i}");
    }
    for id in orig.consts.ids() {
        let v = orig.consts.get(id);
        assert_eq!(orig.consts.lookup(&v), Some(id), "{case}: constant {id:?}");
        assert_eq!(restored.consts.lookup(&v), Some(id), "{case}: constant {id:?}");
    }
    for i in 1..=orig.strings.len() as u32 {
        let id = kiln_ast::StringLitId::new(i);
        let (enc, units) = orig.strings.get(id);
        let units = units.to_vec();
        assert_eq!(restored.strings.intern(enc, &units), id, "{case}: string {i}");
        assert_eq!(orig.strings.intern(enc, &units), id, "{case}: string {i}");
    }
    // New content gets the same new ids on both.
    for ast in [&mut *orig, &mut restored] {
        let last = kiln_ast::QualType::unqual(TypeId::new(n_types - 1));
        let once = ast.types.pointer_to(last);
        let twice = ast.types.pointer_to(once);
        let new_list = ast.types.arg_list(&[kiln_ast::types::TemplateArg::ty(twice)]);
        let s = ast.strings.intern(kiln_ast::strings::StringEncoding::Ordinary, b"kiln snapshot");
        let _ = (new_list, s);
    }
    assert!(
        kiln_snap::to_bytes_canonical(&*orig) == kiln_snap::to_bytes_canonical(&restored),
        "{case}: canonical bytes after adding the same content"
    );
}

/// Compiles the prefix `include_lines` (one `#include` per line, given on
/// standard input) with `flags` and runs [`check_round_trip`] on its AST.
/// `false` (and a note) when the toolchain is absent.
fn run_case(case: &'static str, flags: &[&str], text: &str) -> bool {
    let root = root();
    let mut argv: Vec<String> = vec![
        "-fsyntax-only".into(),
        "-resource-dir".into(),
        root.join("resource").to_string_lossy().into_owned(),
    ];
    argv.extend(flags.iter().map(|&f| f.to_owned()));
    argv.extend(["-x".into(), "c++".into(), "-".into()]);
    let size = crate::templ_opts::stack_size_of(&argv);
    let text = text.to_owned();
    let worker = std::thread::Builder::new().name(format!("snap-{case}")).stack_size(size);
    let handle = worker
        .spawn(move || {
            let ran = std::rc::Rc::new(std::cell::Cell::new(false));
            let flag = std::rc::Rc::clone(&ran);
            OBSERVER.with(|o| {
                *o.borrow_mut() = Some(Box::new(move |ast, sm, main| {
                    flag.set(true);
                    check_round_trip(case, ast, sm, main);
                }));
            });
            let stderr = crate::SharedWriter::new(Vec::new());
            let io = crate::Io {
                stdout: Box::new(std::io::sink()),
                stderr: stderr.clone(),
                stdin: Box::new(std::io::Cursor::new(text.into_bytes())),
            };
            let code = crate::run_as("kiln++", &argv, io);
            assert_eq!(code, 0, "{case}: the prefix does not compile");
            assert!(ran.get(), "{case}: the syntax job did not reach the end of the unit");
        })
        .expect("spawn");
    handle.join().unwrap_or_else(|p| std::panic::resume_unwind(p));
    true
}

/// The header set `bench/pch/<case>.h` as `#include` lines of its own.
fn header_set(case: &str) -> String {
    let path = root().join(format!("bench/pch/{case}.h"));
    format!("#include \"{}\"\n", path.display())
}

/// `mid`: `<algorithm>`, `<map>`, `<string>`, `<vector>` (libstdc++).
#[test]
fn snapshot_round_trip_mid() {
    run_case("mid", &["-std=c++26"], &header_set("mid"));
}

/// The declaration extents (spec/ast.md §19, WP-2090) survive the
/// snapshot: a prefix of macros, templates, namespaces and declarator
/// groups, parsed with the table on, and `mid`'s headers.
#[test]
fn snapshot_round_trip_decl_extents() {
    let text = "#define DECL(t, n) t n = 0;\n\
                namespace a::b { DECL(int, x) inline namespace v { int y, *z; } }\n\
                template<class T> requires (sizeof(T) > 1) struct S { T m; void f() = delete; };\n\
                template<> struct S<long> { };\n\
                extern \"C\" int c_fn(int);\n\
                namespace q = a::b;\n\
                int g(int p = 1) try { return p; } catch (...) { return 0; }\n";
    let flags = ["-std=c++26", "-fkiln-decl-extents"];
    run_case("extents", &flags, text);
    run_case("extents-mid", &flags, &header_set("mid"));
}

/// Clause extents (spec/ast.md §27, WP-3703) survive a PCH snapshot round trip.
#[test]
fn snapshot_round_trip_clause_extents() {
    let text = "struct A { int x; A(int v) : x(v) {} };\n\
                struct [[maybe_unused]] B : virtual public A {\n\
                    int y;\n\
                    B(int v) : A(v), y(v + 1) {}\n\
                };\n\
                template<class T, int N = 1> struct Box { T v; };\n\
                template<class T> struct Box<T*, 2> { T *p; };\n\
                Box<Box<int>> bb;\n\
                inline int run(int x) {\n\
                    auto f = [=, y = x + 1]() { return x + y; };\n\
                    [[likely]] return f();\n\
                }\n";
    let flags = ["-std=c++26", "-fkiln-clause-extents"];
    run_case("clause-extents", &flags, text);
}

/// The resolved designators of `__builtin_offsetof` (WP-2360) survive
/// the snapshot: a member, a member of a base, an index, the
/// instantiation of a template's (and its pattern, which has none).
#[test]
fn snapshot_round_trip_offsetof() {
    let text = "struct A { int x, y; };\n\
                struct B : A {};\n\
                struct Arr { int a[4]; };\n\
                inline unsigned long f() { return __builtin_offsetof(A, y); }\n\
                inline unsigned long g() { return __builtin_offsetof(B, x); }\n\
                inline unsigned long h() { return __builtin_offsetof(Arr, a[2]); }\n\
                template <class T> unsigned long t() { return __builtin_offsetof(T, y); }\n\
                inline unsigned long u() { return t<A>(); }\n";
    run_case("offsetof", &["-std=c++26"], text);
}

/// GCC 16.1 libstdc++'s `<meta>` with nine common headers, the way the
/// harness's `--meta-header` mode compiles it (spec/harness.md); skipped
/// when the toolchain is absent.
#[test]
fn snapshot_round_trip_meta() {
    // `.toolchain/` sits in some ancestor of the checkout (worktrees are
    // nested in it).
    let image = ".toolchain/gcc-16.1.0-image/usr/local";
    let Some(gcc) = root().ancestors().map(|a| a.join(image)).find(|g| g.join("include").is_dir())
    else {
        eprintln!("unsupported: snapshot_round_trip_meta: no {image} above the checkout");
        return;
    };
    let text = "#include <meta>\n#include <vector>\n#include <string>\n#include <map>\n\
                #include <optional>\n#include <variant>\n#include <tuple>\n\
                #include <functional>\n#include <algorithm>\n#include <memory>\n";
    let toolchain = format!("--gcc-toolchain={}", gcc.display());
    let flags: &'static [&'static str] = Box::leak(vec!["-std=c++26"].into_boxed_slice());
    let mut all = flags.to_vec();
    all.push(&toolchain);
    run_case("meta", &all, text);
}

/// `gnu`: `<bits/stdc++.h>` (libstdc++); slow in a debug build.
#[test]
#[ignore = "minutes in a debug build; run in release (see the module docs)"]
fn snapshot_round_trip_gnu() {
    run_case("gnu", &["-std=c++26"], &header_set("gnu"));
}

/// `lcx`: 106 libc++ headers; slow in a debug build.
#[test]
#[ignore = "minutes in a debug build; run in release (see the module docs)"]
fn snapshot_round_trip_lcx() {
    run_case("lcx", &["-std=c++26", "-stdlib=libc++"], &header_set("lcx"));
}

/// Decodes the snapshot file `$KILN_SNAP_DECODE` and prints the peak RSS
/// of the process (a measurement, not a check).
#[test]
#[ignore = "a measurement: needs KILN_SNAP_DECODE"]
fn decode_file() {
    let Some(path) = std::env::var_os("KILN_SNAP_DECODE") else { return };
    let bytes = std::fs::read(&path).expect("read the snapshot");
    let before = peak_rss_kib();
    let t = Instant::now();
    let ast: Ast = kiln_snap::from_bytes(&bytes).expect("decode");
    let ms = t.elapsed().as_secs_f64() * 1e3;
    eprintln!(
        "decode {}: {ms:.1} ms, peak RSS {} KiB (before decoding {before} KiB, file {} bytes), {} decls",
        PathBuf::from(path).display(),
        peak_rss_kib(),
        bytes.len(),
        ast.decls.len()
    );
}

/// Truncations and bit flips of the `mid` snapshot never panic: decoding
/// gives an error or a value (spec/snap.md "Errors").
#[test]
fn snapshot_corruption_mid() {
    let root = root();
    let argv: Vec<String> = vec![
        "-fsyntax-only".into(),
        "-resource-dir".into(),
        root.join("resource").to_string_lossy().into_owned(),
        "-std=c++26".into(),
        "-x".into(),
        "c++".into(),
        "-".into(),
    ];
    let size = crate::templ_opts::stack_size_of(&argv);
    let text = header_set("mid");
    let worker = std::thread::Builder::new().name("snap-corrupt".into()).stack_size(size);
    worker
        .spawn(move || {
            OBSERVER.with(|o| {
                *o.borrow_mut() = Some(Box::new(|ast: &mut Ast, _: &SourceManager, _| {
                    corrupt(&kiln_snap::to_bytes(&*ast));
                }));
            });
            let io = crate::Io {
                stdout: Box::new(std::io::sink()),
                stderr: crate::SharedWriter::new(Vec::new()),
                stdin: Box::new(std::io::Cursor::new(text.into_bytes())),
            };
            assert_eq!(crate::run_as("kiln++", &argv, io), 0);
        })
        .expect("spawn")
        .join()
        .unwrap_or_else(|p| std::panic::resume_unwind(p));
}

/// Decodes truncations of `bytes` at a spread of offsets (every byte of
/// the first 4 KiB, then about 400 more), and copies with one bit flipped
/// at about 400 offsets: each is an error or an AST, never a panic.
fn corrupt(bytes: &[u8]) {
    let n = bytes.len();
    let step = (n / 400).max(1);
    let offsets: Vec<usize> = (0..n.min(4096)).chain((4096..n).step_by(step)).collect();
    for &cut in &offsets {
        assert!(kiln_snap::from_bytes::<Ast>(&bytes[..cut]).is_err(), "truncation at {cut}");
    }
    let mut copy = bytes.to_vec();
    for (k, &at) in offsets.iter().step_by(11).enumerate() {
        let bit = 1u8 << (k % 8);
        copy[at] ^= bit;
        let _ = kiln_snap::from_bytes::<Ast>(&copy);
        copy[at] ^= bit;
    }
}

/// Collects `(ExprKind, Option<written text>)` for every expression in the
/// first specialization of function template `name`.
fn first_spec_extent_texts(
    ast: &Ast,
    sm: &SourceManager,
    name: &str,
) -> Vec<(kiln_ast::expr::ExprKind, Option<String>)> {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::stmt::StmtKind;
    use kiln_ast::{ExprId, StmtId};
    use kiln_lex::{LexOptions, Std};
    use kiln_parse::ExprExtents;

    let tmpl = ast
        .decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|sym| ast.symbols().as_str(sym) == name)
        })
        .expect("restored template");
    let spec = ast.templates.specs_of(tmpl)[0];
    let body = ast.decls.function(spec).and_then(|f| f.body).expect("spec body");
    let extents = ExprExtents::new(ast, sm, ast.symbols(), LexOptions::new(Std::Cxx20));
    let mut stmt_stack: Vec<StmtId> = vec![body];
    let mut expr_stack: Vec<ExprId> = Vec::new();
    while let Some(s) = stmt_stack.pop() {
        match ast.stmts.get(s).kind() {
            StmtKind::CompoundStmt => {
                stmt_stack.extend(ast.lists.iter::<StmtId>(ast.stmts.compound_body(s)));
            }
            StmtKind::ReturnStmt => {
                if let Some(e) = ast.stmts.return_value(s) {
                    expr_stack.push(e);
                }
            }
            other => panic!("unexpected stmt kind: {other:?}"),
        }
    }
    let mut out = Vec::new();
    let mut kids = Vec::new();
    while let Some(e) = expr_stack.pop() {
        let txt = extents
            .written_range(e)
            .map(|(f, b, end)| sm.text(f)[b as usize..end as usize].to_owned());
        out.push((ast.exprs.get(e).kind(), txt));
        kids.clear();
        ast.exprs.children_into(e, &ast.lists, &mut kids);
        expr_stack.extend_from_slice(&kids);
    }
    out
}

/// WP-3724: a dependent `T(a, b)` restored from a PCH snapshot keeps its `(`
/// so its instantiated aggregate `CXXParenListInitExpr` has extent `"(a, b)"`.
#[test]
fn dependent_construct_paren_extent_pch_round_trip() {
    use kiln_ast::expr::ExprKind;

    let dir = std::env::temp_dir().join(format!("kiln-snap-wp3724-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let hdr = dir.join("h.h");
    let pch = dir.join("h.pch");
    let src = dir.join("use.cpp");
    std::fs::write(
        &hdr,
        b"struct A { int x, y; };\n\
          template <class T> T make(int a, int b) { return T(a, b); }\n",
    )
    .expect("write header");
    std::fs::write(&src, b"int main() { return make<A>(1, 2).y - 2; }\n").expect("write source");

    let build_argv: Vec<String> = vec![
        "-std=c++20".into(),
        "-x".into(),
        "c++-header".into(),
        hdr.to_string_lossy().into_owned(),
        "-o".into(),
        pch.to_string_lossy().into_owned(),
    ];
    let build_io = crate::Io {
        stdout: Box::new(std::io::sink()),
        stderr: crate::SharedWriter::new(Vec::new()),
        stdin: Box::new(std::io::empty()),
    };
    assert_eq!(crate::run_as("kiln++", &build_argv, build_io), 0, "pch build failed");

    let use_argv: Vec<String> = vec![
        "-std=c++20".into(),
        "-fkiln-pch-snapshot=load".into(),
        "-include-pch".into(),
        pch.to_string_lossy().into_owned(),
        "-fsyntax-only".into(),
        src.to_string_lossy().into_owned(),
    ];
    let observed = std::sync::Arc::new(std::sync::Mutex::new(None));
    let observed_c = observed.clone();
    OBSERVER.with(|o| {
        *o.borrow_mut() = Some(Box::new(move |ast: &mut Ast, sm: &SourceManager, _| {
            *observed_c.lock().unwrap() = Some(first_spec_extent_texts(ast, sm, "make"));
        }));
    });
    let use_io = crate::Io {
        stdout: Box::new(std::io::sink()),
        stderr: crate::SharedWriter::new(Vec::new()),
        stdin: Box::new(std::io::empty()),
    };
    let rc = crate::run_as("kiln++", &use_argv, use_io);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(rc, 0, "pch load failed");
    let nodes = observed.lock().unwrap().take().expect("observer ran");
    assert!(
        nodes
            .iter()
            .any(|(k, t)| *k == ExprKind::CXXFunctionalCastExpr && t.as_deref() == Some("T(a, b)")),
        "missing CXXFunctionalCastExpr `T(a, b)` in {nodes:?}"
    );
    assert!(
        nodes
            .iter()
            .any(|(k, t)| *k == ExprKind::CXXParenListInitExpr && t.as_deref() == Some("(a, b)")),
        "missing CXXParenListInitExpr `(a, b)` in {nodes:?}"
    );
}

/// WP-5216: `ColdExprData::copy_origin` (and `Ast::decl_reachable_exprs` /
/// `WrittenRefs::pattern_node_entries`) survive a real PCH snapshot restore
/// (`FORMAT_VERSION` 329) at both `-fclang-compat=19` and `-fclang-compat=22`.
#[test]
#[allow(clippy::too_many_lines)]
fn friend_copy_origin_survives_real_pch_restore() {
    use kiln_ast::decl::{DeclFlags, DeclKind};
    use kiln_ast::expr::ExprKind;
    use std::collections::BTreeSet;

    struct BufWriter(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
    impl Write for BufWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let header = r"
template <bool, class T> struct EnableIf {};
template <class T> struct EnableIf<true, T> { using type = T; };
template <class T> struct IsChar { static constexpr bool value = false; };
template <> struct IsChar<char> { static constexpr bool value = true; };

template <class C> struct Iter;
template <class C>
typename EnableIf<IsChar<C>::value, int>::type find_it(Iter<C>);

template <class C> struct Iter {
  template <class C2>
  friend typename EnableIf<IsChar<C2>::value, int>::type find_it(Iter<C2>);
};

template <class T> struct Traits {
  static constexpr bool a = true;
  static constexpr bool b = false;
};

template <class U>
  requires (Traits<U>::a | Traits<U>::b)
struct Box {};

template <class U>
  requires (Traits<U>::a | Traits<U>::b)
void fn_or(U);

template <class T> struct Host {
  template <class U>
    requires (Traits<U>::a | Traits<U>::b)
  friend struct Box;

  template <class U>
    requires (Traits<U>::a | Traits<U>::b)
  friend void fn_or(U);
};

inline Iter<char> g_ic;
inline Host<int> g_hi;
";
    let consumer = "Iter<int> u_ii;\nHost<long> u_hl;\n";

    for compat in [19u32, 22] {
        let dir = std::env::temp_dir()
            .join(format!("kiln-pch-friend-copy-origin-{}-{compat}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let hdr = dir.join("h.h");
        let pch = dir.join("h.h.pch");
        let src = dir.join("m.cpp");
        std::fs::write(&hdr, header).unwrap();
        std::fs::write(&src, consumer).unwrap();
        let compat_flag = format!("-fclang-compat={compat}");

        let build_argv: Vec<String> = vec![
            "-std=c++20".into(),
            compat_flag.clone(),
            "-x".into(),
            "c++-header".into(),
            "-fkiln-written-refs".into(),
            "-fkiln-written-ref-keys".into(),
            hdr.to_string_lossy().into_owned(),
            "-o".into(),
            pch.to_string_lossy().into_owned(),
        ];
        let build_io = crate::Io {
            stdout: Box::new(std::io::sink()),
            stderr: crate::SharedWriter::new(Vec::new()),
            stdin: Box::new(std::io::empty()),
        };
        assert_eq!(crate::run_as("kiln++", &build_argv, build_io), 0, "compat={compat} pch build");

        let use_argv: Vec<String> = vec![
            "-std=c++20".into(),
            compat_flag,
            "-v".into(),
            "-fkiln-pch-snapshot=load".into(),
            "-fkiln-written-refs".into(),
            "-fkiln-written-ref-keys".into(),
            "-include-pch".into(),
            pch.to_string_lossy().into_owned(),
            "-fsyntax-only".into(),
            src.to_string_lossy().into_owned(),
        ];
        let observed = std::sync::Arc::new(std::sync::Mutex::new(None));
        let observed_c = observed.clone();
        OBSERVER.with(|o| {
            *o.borrow_mut() = Some(Box::new(move |ast: &mut Ast, _: &SourceManager, _| {
                let mut pat_exprs = BTreeSet::new();
                let mut pat_friends = 0usize;
                let mut inst_friends = 0usize;
                for d in ast.decls.ids() {
                    let n = ast.decls.get(d);
                    if n.kind() != DeclKind::Friend {
                        continue;
                    }
                    let is_pat =
                        n.ctx().is_some_and(|c| ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX));
                    if is_pat {
                        pat_friends += 1;
                        for r in ast.decl_reachable_exprs(d) {
                            assert!(!r.is_copy);
                            pat_exprs.insert(r.expr);
                        }
                    } else {
                        inst_friends += 1;
                    }
                }
                let mut dep_ref_copies = 0usize;
                let mut binop_copies = 0usize;
                for d in ast.decls.ids() {
                    let n = ast.decls.get(d);
                    if n.kind() != DeclKind::Friend
                        || n.ctx().is_some_and(|c| ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX))
                    {
                        continue;
                    }
                    for r in ast.decl_reachable_exprs(d) {
                        assert_eq!(r.copy_origin, ast.copy_origin(r.expr));
                        assert_eq!(r.is_copy, ast.is_friend_copy(r.expr));
                        if let Some(orig) = r.copy_origin {
                            assert!(r.is_copy);
                            assert!(pat_exprs.contains(&orig));
                            assert!(!ast.is_friend_copy(orig));
                            match ast.exprs.get(r.expr).kind() {
                                ExprKind::DependentScopeDeclRefExpr => dep_ref_copies += 1,
                                ExprKind::BinaryOperator => binop_copies += 1,
                                _ => {}
                            }
                        } else if !r.is_copy {
                            assert!(pat_exprs.contains(&r.expr));
                        }
                    }
                }
                for p in ast.written_refs.pattern_node_entries(ast) {
                    assert_eq!(p.is_copy, ast.written_refs.pattern_node_is_copy(ast, p.node));
                    if let Some(e) = p.node.expr() {
                        assert_eq!(p.copy_origin, ast.copy_origin(e));
                        assert_eq!(p.is_copy, ast.is_friend_copy(e));
                    }
                }
                *observed_c.lock().unwrap() =
                    Some((pat_friends, inst_friends, dep_ref_copies, binop_copies));
            }));
        });
        let err_buf = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
        let use_io = crate::Io {
            stdout: Box::new(std::io::sink()),
            stderr: crate::SharedWriter::new(BufWriter(err_buf.clone())),
            stdin: Box::new(std::io::empty()),
        };
        let rc = crate::run_as("kiln++", &use_argv, use_io);
        let stderr = String::from_utf8_lossy(&err_buf.lock().unwrap()).into_owned();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(rc, 0, "compat={compat} pch load failed:\n{stderr}");
        assert!(stderr.contains("snapshot matches; restoring it"), "compat={compat}:\n{stderr}");
        assert_eq!(
            observed.lock().unwrap().take(),
            Some((3, 6, 6, 2)),
            "compat={compat}: restored AST copy-origin counts"
        );
    }
}

/// WP-5216: a friend class instantiated in the PCH header whose hidden-friend
/// body (with synthesized condition-variable expressions) and friend function
/// template specialization are instantiated in the consumer TU settles cleanly
/// on the restored AST with zero unaccounted nodes and zero orphaned entries.
#[test]
#[allow(clippy::too_many_lines)]
fn friend_copy_origin_consumer_body_survives_real_pch_restore() {
    use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind};
    use std::collections::BTreeSet;

    struct BufWriter(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
    impl Write for BufWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let header = r"
template <class T> struct Box {
  T v;
  friend int run_box(const Box& b) {
    int s = 0;
    while (T w = 0) s += w;
    T t{b.v};
    return s + t;
  }
  template <class U>
  friend int add_box(const Box& b, U u) {
    T x = b.v;
    return x + static_cast<int>(u);
  }
};
inline Box<int> g_bi{1};
";
    let consumer = r"
int use_boxes() {
  Box<long> b2{2};
  return run_box(g_bi) + add_box(g_bi, 3L) + run_box(b2);
}
";

    for compat in [19, 22] {
        let dir = std::env::temp_dir()
            .join(format!("kiln-pch-friend-body-{}-{compat}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let hdr = dir.join("h.h");
        let pch = dir.join("h.h.pch");
        let src = dir.join("m.cpp");
        std::fs::write(&hdr, header).unwrap();
        std::fs::write(&src, consumer).unwrap();
        let compat_flag = format!("-fclang-compat={compat}");

        let build_argv: Vec<String> = vec![
            "-std=c++20".into(),
            compat_flag.clone(),
            "-x".into(),
            "c++-header".into(),
            "-fkiln-written-refs".into(),
            "-fkiln-written-ref-keys".into(),
            hdr.to_string_lossy().into_owned(),
            "-o".into(),
            pch.to_string_lossy().into_owned(),
        ];
        let build_io = crate::Io {
            stdout: Box::new(std::io::sink()),
            stderr: crate::SharedWriter::new(Vec::new()),
            stdin: Box::new(std::io::empty()),
        };
        assert_eq!(crate::run_as("kiln++", &build_argv, build_io), 0, "compat={compat} pch build");

        let use_argv: Vec<String> = vec![
            "-std=c++20".into(),
            compat_flag,
            "-v".into(),
            "-fkiln-pch-snapshot=load".into(),
            "-fkiln-written-refs".into(),
            "-fkiln-written-ref-keys".into(),
            "-include-pch".into(),
            pch.to_string_lossy().into_owned(),
            "-fsyntax-only".into(),
            src.to_string_lossy().into_owned(),
        ];
        let observed = std::sync::Arc::new(std::sync::Mutex::new(None));
        let observed_c = observed.clone();
        OBSERVER.with(|o| {
            *o.borrow_mut() = Some(Box::new(move |ast: &mut Ast, _: &SourceManager, _| {
                for e in ast.unreachable_exprs() {
                    assert!(!ast.is_friend_copy(e), "orphaned friend copy on restored PCH AST");
                }
                let mut pat_exprs = BTreeSet::new();
                let mut inst_roots = Vec::new();
                for d in ast.decls.ids() {
                    let n = ast.decls.get(d);
                    if n.kind() == DeclKind::Friend {
                        let Some(c) = n.ctx() else { continue };
                        if ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX) {
                            for r in ast.decl_reachable_exprs(d) {
                                assert!(!r.is_copy);
                                pat_exprs.insert(r.expr);
                            }
                        } else if ast.spec_info(c).is_some() || ast.instantiated_from(c).is_some() {
                            inst_roots.push(d);
                        }
                    } else if n.kind() == DeclKind::Function
                        && let Some((_, info)) = ast.spec_info(d)
                        && ast
                            .template_info(info.template)
                            .and_then(|ti| ti.pattern)
                            .map(|p| ast.definition(p).unwrap_or(p))
                            .is_some_and(|p| ast.decls.get(p).misc().friend() != FriendKind::None)
                    {
                        inst_roots.push(d);
                    }
                }
                let mut copies = 0usize;
                let mut synth = 0usize;
                let mut inst_exprs = BTreeSet::new();
                for &d in &inst_roots {
                    for r in ast.decl_reachable_exprs(d) {
                        inst_exprs.insert(r.expr);
                        assert_eq!(r.copy_origin, ast.copy_origin(r.expr));
                        assert_eq!(r.is_copy, ast.is_friend_copy(r.expr));
                        if let Some(orig) = r.copy_origin {
                            assert!(r.is_copy);
                            assert!(pat_exprs.contains(&orig));
                            assert!(!ast.is_friend_copy(orig));
                            copies += 1;
                        } else if r.is_copy {
                            synth += 1;
                        } else {
                            assert!(pat_exprs.contains(&r.expr), "unaccounted non-copy");
                        }
                    }
                }
                for entry in ast.reachable_expr_entries() {
                    if entry.is_copy {
                        assert!(
                            inst_exprs.contains(&entry.expr),
                            "non-friend expression marked is_friend_copy on restored PCH AST"
                        );
                    }
                }
                *observed_c.lock().unwrap() = Some((inst_roots.len(), copies, synth));
            }));
        });
        let err_buf = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
        let use_io = crate::Io {
            stdout: Box::new(std::io::sink()),
            stderr: crate::SharedWriter::new(BufWriter(err_buf.clone())),
            stdin: Box::new(std::io::empty()),
        };
        let rc = crate::run_as("kiln++", &use_argv, use_io);
        let stderr = String::from_utf8_lossy(&err_buf.lock().unwrap()).into_owned();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(rc, 0, "compat={compat} pch load failed:\n{stderr}");
        assert!(stderr.contains("snapshot matches; restoring it"), "compat={compat}:\n{stderr}");
        let (roots, copies, synth) = observed.lock().unwrap().take().unwrap();
        assert_eq!(roots, 5, "compat={compat}: 2x2 inst friends + add_box<long>");
        assert!(copies > 0, "compat={compat}: expected pattern-backed copies");
        assert!(
            synth >= 2,
            "compat={compat}: expected synthesized condition-var copies, got {synth}"
        );
    }
}
