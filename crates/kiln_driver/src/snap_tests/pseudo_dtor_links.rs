//! The written qualifiers of pseudo-destructor-names (spec/ast.md §18.11.1,
//! WP-5579) after a native PCH restore. The module image half is
//! `tests/written_refs_pseudo_dtor.rs`.

use std::cell::RefCell;
use std::rc::Rc;

use kiln_ast::expr::ExprKind;
use kiln_ast::written_refs::{QualLink, RefQualifier, WrittenRefId};
use kiln_ast::{Ast, ExprId, RawId as _};
use kiln_source::{Loc, SourceManager};

use super::{Check, OBSERVER};
use crate::pch_snapshot::Capture;

/// Every form, those a declaration image refuses included.
const HEADER: &str = concat!(
    include_str!("../../tests/fixtures/pseudo_dtor_forms.hpp"),
    "template <class U> struct C { ~C() {} typedef C D; };
template <class T, class P> void l1(P *p) { p->C<T>::~D(); }
template <class T, class P> void l2(P &p) { p.T::~Q(); }
struct H { struct Inner { ~Inner() {} }; };
template <class T> void l3(typename T::Inner *p) { p->T::Inner::~Inner(); }
template <class T> auto l4(T *p) -> decltype(p->B::~B()) {}
"
);

const USE: &str = "\
void uses(B *b, N::Q *q, N::X<int> *x, int *i, C<int> *c, H::Inner *h) {
  f1(b); f2(b); f2(i); f3(q); f4(q); f5(b); f6(b); f7(*b); D1<int>().f(); D2<B>().f();
  f8<int>(x); f9(b); f11(i); f12(1); f13(1); M<int>().m(i); f14(b); f15(b); f16(i);
  l1<int>(c); l2<N::Q>(*q); l3<H>(h); l4(b);
}
";

fn at(sm: &SourceManager, loc: Loc) -> String {
    let lc = sm.line_col(loc).expect("a file location");
    format!("{}:{}", lc.line, lc.col)
}

fn row(ast: &Ast, sm: &SourceManager, id: WrittenRefId) -> String {
    let r = ast.written_refs.get(id);
    format!("{}@{}", sm.span_text(r.range).expect("the entry's text"), at(sm, r.range.lo))
}

fn components(ast: &Ast, sm: &SourceManager, mut q: RefQualifier) -> String {
    let mut out = String::new();
    loop {
        match q.link() {
            QualLink::None => return out,
            QualLink::Global => return format!("::{out}"),
            QualLink::Specifier => return format!("(specifier)::{out}"),
            QualLink::Entry(id) => {
                q = ast.written_refs.get(id).qualifier;
                out = format!("{}::{out}", row(ast, sm, id));
            }
        }
    }
}

/// Runs kiln++ and returns a line per pseudo-destructor of the unit, in
/// creation order, with the number of links.
fn links(args: &[&str]) -> (Vec<String>, usize, String) {
    let args = args.iter().map(|&s| s.to_owned()).collect::<Vec<_>>();
    let seen = Rc::new(RefCell::new((Vec::new(), 0)));
    let out = Rc::clone(&seen);
    let check: Check = Box::new(move |ast, sm, _| {
        let refs = &ast.written_refs;
        let ids = (1..=u32::try_from(ast.exprs.len()).unwrap()).filter_map(ExprId::from_raw);
        let lines = ids
            .filter(|&e| ast.exprs.get(e).kind() == ExprKind::CXXPseudoDestructorExpr)
            .map(|e| {
                let link = refs.pseudo_dtor_link(e).map(|l| {
                    let name = l.name.map_or("(no row)".to_owned(), |id| row(ast, sm, id));
                    format!("{}~{name}", components(ast, sm, l.qualifier))
                });
                format!("{} {link:?}", at(sm, ast.exprs.get(e).loc()))
            })
            .collect();
        *out.borrow_mut() = (lines, refs.pseudo_dtor_links().len());
    });
    OBSERVER.with(|o| *o.borrow_mut() = Some(check));
    let capture = Capture::default();
    let io = crate::Io {
        stdout: Box::new(std::io::sink()),
        stderr: crate::SharedWriter::new(capture.clone()),
        stdin: Box::new(std::io::empty()),
    };
    let code = crate::run_as("kiln++", &args, io);
    let stderr = capture.text();
    assert_eq!(code, 0, "kiln++ {args:?}\n{stderr}");
    OBSERVER.with(|o| assert!(o.borrow_mut().take().is_none() || args.contains(&"-o".to_owned())));
    let (lines, n) = seen.take();
    (lines, n, stderr)
}

#[test]
fn a_pch_has_the_links_of_the_text() {
    let dir = std::env::temp_dir().join(format!("kiln-snap-wp5579-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name| dir.join(name).into_os_string().into_string().unwrap();
    let (header, pch, main) = (path("h.h"), path("h.pch"), path("use.cpp"));
    std::fs::write(&header, HEADER).unwrap();
    std::fs::write(&main, USE).unwrap();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let on = ["-std=c++20", compat, "-fkiln-written-refs"];
        let run = |flags: &[&str], args: &[&str]| links(&[flags, args].concat());
        run(&on, &["-x", "c++-header", &header, "-o", &pch]);
        let (text, n, _) = run(&on, &["-fsyntax-only", "-include", &header, &main]);
        let from_pch = ["-v", "-fsyntax-only", "-include-pch", &pch, &main];
        let (restored, m, said) = run(&on, &from_pch);
        assert!(said.contains("snapshot matches; restoring it"), "{said}");
        assert_eq!(restored, text, "{compat}");
        let linked = text.iter().filter(|l| l.contains("Some(")).count();
        assert_eq!((text.len(), linked, n, m), (33, 32, 32, 32), "{compat}: {text:#?}");

        // A consumer that records nothing keeps nothing of the section.
        let (off, n, said) = run(&on[..2], &from_pch);
        assert!(said.contains("snapshot matches; restoring it"), "{said}");
        assert_eq!((off.len(), n), (text.len(), 0), "{compat}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
