//! The written qualifiers of pseudo-destructor-names (spec/ast.md
//! §18.11.1, WP-5579) through a module image: what an importer reads
//! is what it reads from the text. The PCH half is
//! `src/snap_tests/pseudo_dtor_links.rs` (this entry refuses one).

#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use kiln_ast::expr::ExprKind;
use kiln_ast::written_refs::{QualLink, RefQualifier, WrittenRefId};
use kiln_ast::{Ast, ExprId, RawId as _};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_source::{Loc, SourceManager, Span};
use scratch::scratch;

/// Forms a declaration image carries.
const CARRIED: &str = include_str!("fixtures/pseudo_dtor_forms.hpp");

/// Forms a declaration image refuses: `~D` found in the qualifier's class
/// at instantiation, a dependent component, one in a type's expression.
const REFUSED: [&str; 4] = [
    "template <class U> struct C { ~C() {} typedef C D; };
template <class T, class P> void r(P *p) { p->C<T>::~D(); }
",
    "template <class T, class P> void r(P &p) { p.T::~Q(); }
",
    "struct H { struct Inner { ~Inner() {} }; };
template <class T> void r(typename T::Inner *p) { p->T::Inner::~Inner(); }
",
    "struct B { ~B() {} };
template <class T> auto r(T *p) -> decltype(p->B::~B()) {}
",
];

const USES: &str = "\
void uses(B *b, N::Q *q, N::X<int> *x, int *i) {
  f1(b); f2(b); f2(i); f3(q); f4(q); f5(b); f6(b); f7(*b); D1<int>().f(); D2<B>().f();
  f8<int>(x); f9(b); f11(i); f12(1); f13(1); M<int>().m(i); f14(b); f15(b); f16(i);
}
";

fn kiln(dir: &Path, args: &[&str]) -> String {
    let o = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .args(args)
        .current_dir(dir)
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "kiln++ {args:?}:\n{stderr}");
    stderr
}

fn row(ast: &Ast, sm: &SourceManager, id: WrittenRefId) -> String {
    let r = ast.written_refs.get(id);
    let text = sm.span_text(Span::new(r.range.lo, r.range.hi)).expect("the entry's text");
    format!("{text}@{}<{}>", at(sm, r.range.lo), r.role.spelling())
}

fn at(sm: &SourceManager, loc: Loc) -> String {
    let lc = sm.line_col(loc).expect("a file location");
    format!("{}:{}", lc.line, lc.col)
}

fn components(ast: &Ast, sm: &SourceManager, mut q: RefQualifier) -> String {
    let mut out = String::new();
    loop {
        let one = match q.link() {
            QualLink::None => return out,
            QualLink::Global => return format!("::{out}"),
            QualLink::Specifier => return format!("(specifier)::{out}"),
            QualLink::Entry(id) => {
                q = ast.written_refs.get(id).qualifier;
                row(ast, sm, id)
            }
        };
        out = format!("{one}::{out}");
    }
}

/// A line per pseudo-destructor, in creation order.
fn links(args: &[&str], dir: &Path, main: &str) -> Vec<String> {
    let mut all = vec!["-std=c++20".to_owned(), "-fsyntax-only".to_owned()];
    all.extend(args.iter().map(|&a| a.to_owned()));
    all.push(dir.join(main).to_str().unwrap().to_owned());
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    let report = run_front_end("kiln++", &all, opts, |fe| {
        let (ast, sm) = (fe.ast, fe.sm);
        let lines = (1..=u32::try_from(ast.exprs.len()).unwrap())
            .filter_map(ExprId::from_raw)
            .filter(|&e| ast.exprs.get(e).kind() == ExprKind::CXXPseudoDestructorExpr)
            .map(|e| {
                let object = ast.exprs.get(ast.exprs.pseudo_destructor(e).0).ty();
                let dep = if ast.types.is_dependent(object) { "dep " } else { "" };
                let link = ast.written_refs.pseudo_dtor_link(e).map(|l| {
                    let name = l.name.map_or("(no row)".to_owned(), |id| row(ast, sm, id));
                    format!("{}~{name}", components(ast, sm, l.qualifier))
                });
                format!("{} {dep}{link:?}", at(sm, ast.exprs.get(e).loc()))
            })
            .collect::<Vec<_>>();
        let any = lines.iter().any(|l| l.contains("Some("));
        assert_eq!(ast.written_refs.pseudo_dtor_mem_row().is_some(), any);
        lines
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    report.value.unwrap()
}

fn linked(lines: &[String]) -> usize {
    lines.iter().filter(|l| l.contains("Some(")).count()
}

/// Sorted, each line once: an importer may instantiate again what the
/// module instantiated.
fn set(mut lines: Vec<String>) -> Vec<String> {
    lines.sort_unstable();
    lines.dedup();
    lines
}

/// Precompiles `m.cppm` with a declaration image if one can carry it, and
/// compares what an importer reads with and without the image. Returns the
/// importer's lines and whether it used the image.
fn module(dir: &Path, compat: &str, src: &str, uses: &str) -> (Vec<String>, bool) {
    fs::write(dir.join("m.cppm"), src).unwrap();
    fs::write(dir.join("i.cpp"), format!("import m;\n{uses}")).unwrap();
    let pcm = dir.join("m.pcm");
    let flags = ["-std=c++20", compat, "-fkiln-written-refs", "-fkiln-bmi-image", "-v"];
    let out = ["--precompile", "-x", "c++-module", "m.cppm", "-o", "m.pcm"];
    let made = kiln(dir, &[&flags[..], &out[..]].concat());
    let import =
        kiln(dir, &[&flags[..], &["-fsyntax-only", "-fmodule-file=m=m.pcm", "i.cpp"]].concat());
    let image = import.contains("imported 'm' from its declaration image");
    assert_eq!(image, made.contains("with a declaration image"), "{made}\n{import}");
    let file = format!("-fmodule-file=m={}", pcm.to_str().unwrap());
    let from_image = set(links(&[compat, "-fkiln-bmi-image", &file], dir, "i.cpp"));
    let replayed = set(links(&[compat, &file], dir, "i.cpp"));
    assert_eq!(from_image, replayed, "{compat}: the image against the text of\n{src}");
    (from_image, image)
}

#[test]
fn a_module_image_has_the_links_of_the_text() {
    let dir = scratch("pseudo-dtor-bmi");
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let src = format!("export module m;\nexport {{\n{CARRIED}}}\n");
        let (lines, image) = module(&dir, compat, &src, USES);
        assert!(image);
        assert_eq!((lines.len(), linked(&lines)), (26, 25), "{compat}: {lines:#?}");

        let uses = [
            "void u(C<int> *c) { r<int>(c); }\n",
            "struct Q { ~Q() {} }; void u(Q &q) { r<Q>(q); }\n",
            "void u(H::Inner *i) { r<H>(i); }\n",
            "void u(B *b) { r(b); }\n",
        ];
        for (src, uses) in REFUSED.iter().zip(uses) {
            let src = format!("export module m;\nexport {{\n{src}}}\n");
            let (lines, image) = module(&dir, compat, &src, uses);
            assert!(!image, "{src}");
            assert_eq!((lines.len(), linked(&lines)), (1, 1), "{lines:#?}");
        }
    }
}

/// A pseudo-destructor of a template in the global module fragment has
/// the rows of the preamble's text, which an importer records itself.
#[test]
fn a_link_into_the_preamble_is_the_text_s() {
    let dir = scratch("pseudo-dtor-gmf");
    let gmf = "typedef int I;\ntemplate <class T> void d(T *p) { p->I::~I(); }\n";
    fs::write(dir.join("g.h"), gmf).unwrap();
    let src = "module;\n#include \"g.h\"\nexport module m;\n\
               export inline void mine(int *p) { d(p); }\n\
               export template <class T> void tm(T *p) { d(p); p->T::~T(); }\n";
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let (lines, _) = module(&dir, compat, src, "void u(int *p) { mine(p); tm(p); }\n");
        assert_eq!((lines.len(), linked(&lines)), (4, 4), "{compat}: {lines:#?}");
    }
}

/// The standard library names no destructor with a qualifier: its
/// pseudo-destructors have no link, and the table is not allocated.
fn standard_headers(compat: &str) {
    const HEADERS: &str = "algorithm any array atomic bitset charconv chrono condition_variable \
        deque filesystem format forward_list fstream functional future iomanip iostream list map \
        memory memory_resource mutex numeric optional queue random ranges regex scoped_allocator \
        set shared_mutex span sstream stack string string_view thread tuple unordered_map \
        unordered_set variant vector";
    let dir = scratch(&format!("pseudo-dtor-headers{compat}"));
    let mut src = String::new();
    for h in HEADERS.split_whitespace() {
        writeln!(src, "#include <{h}>").unwrap();
    }
    fs::write(dir.join("all.cpp"), src).unwrap();
    let lines = links(&[compat], &dir, "all.cpp");
    assert!(!lines.is_empty(), "{compat}: the library has pseudo-destructors");
    assert_eq!(linked(&lines), 0, "{compat}: {lines:#?}");
}

#[test]
fn the_standard_headers_have_no_link_at_22() {
    standard_headers("-fclang-compat=22");
}

#[test]
fn the_standard_headers_have_no_link_at_19() {
    standard_headers("-fclang-compat=19");
}
