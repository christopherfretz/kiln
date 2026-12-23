//! Probe (not for commit): do the two dependent-site functions admit a site of an implicit `==`'s clause whose key has no account?
use kiln_ast::ns_lookup::SplitSide;
use kiln_ast::written_refs::{REF_DEPENDENT, RefRole};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::{
    DependentRespellSpelling, OpeningWrapSegment, RequalSession, TemplateIdObserver,
    dependent_site_admissible, dependent_site_respell_admissible,
};

fn probe(compat: u8, label: &str, src: &str, needle: &str, move_site: bool, spell: &str) {
    let dir = std::env::temp_dir().join(format!("kiln-probe-5815-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("p.cpp");
    std::fs::write(&path, src).unwrap();
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = true;
    opts.decl_extents = true;
    opts.pp_record = true;
    opts.record_lookups = true;
    let args = vec!["-std=c++20".to_owned(), "-fsyntax-only".to_owned(), "-w".to_owned(), format!("-fclang-compat={compat}"), path.to_string_lossy().into_owned()];
    let report = run_front_end("kiln++", &args, opts, |fe| {
        let main = fe.main_file.unwrap();
        let at = |n: &str| fe.sm.loc(main, u32::try_from(src.find(n).unwrap()).unwrap());
        let opening = fe.ast.namespace_defs().map(|n| n.decl).find(|&d| fe.ast.decls.get(d).name().as_ident().is_some_and(|s| fe.ast.symbols().as_str(s) == "legacy")).unwrap();
        let (a, b) = if move_site { (SplitSide::Retained, SplitSide::Moved) } else { (SplitSide::Moved, SplitSide::Retained) };
        let cut = at("// CUT");
        let segs = [OpeningWrapSegment { opening, start: None, end: Some(cut), side: a }, OpeningWrapSegment { opening, start: Some(cut), end: None, side: b }];
        let root = fe.ast.symbols().intern("modern");
        let s = RequalSession::with_split_segments(fe.ast, fe.sm, fe.pp.record().unwrap(), &[opening], &segs, root, &[]).unwrap();
        let off = fe.sm.offset_of(at(needle));
        let site = fe.ast.written_refs.iter().find_map(|(id, r)| (r.role == RefRole::Expr && r.flags & REF_DEPENDENT != 0 && fe.sm.offset_of(fe.sm.expansion_loc(r.range.lo)) == off).then_some(id)).expect("site");
        let q = [fe.ast.symbols().intern(spell)];
        println!("{label} c{compat} as-written: {:?}", dependent_site_admissible(&s, site, TemplateIdObserver::CXX20).map(|l| (l.definition.len(), l.adl.len(), l.adl_scope)));
        println!("{label} c{compat} respell ::{spell}: {:?}", dependent_site_respell_admissible(&s, site, DependentRespellSpelling::rooted(&q), TemplateIdObserver::CXX20).map(|c| (c.adl_scope, c.qualified.len())));
    }).unwrap();
    assert_eq!(report.errors, 0, "{label}: {:?}", report.first_error);
}

#[test]
fn probe_5815() {
    const TYPES: &str = "#include <compare>\nnamespace legacy {\nstruct Y { static constexpr bool v = true; };\nstruct N { static constexpr bool v = false; };\nconstexpr bool f(Y) { return true; }\nconstexpr bool f(N) { return true; }\n// CUT\n";
    let clauses = [("short-circuit", "(T::v) || (/*S*/f(T{}))"), ("this", "requires { /*S*/f(this->t()); }"), ("plain", "(/*S*/f(T{}))"), ("lambda", "([](auto x) { return /*S*/f(x); }(T{}))")];
    let holders = [
        ("lambda-generic", "template <class T> constexpr int U() { return [](auto) requires CL { return 1; }(1); }", "U<A>()"),
        ("lambda-nongeneric", "template <class T> constexpr int U() { return [](int) requires CL { return 1; }(1); }", "U<A>()"),
        ("lambda-conversion", "template <class T> constexpr int U() { int (*p)(int) = [](int) requires CL { return 1; }; return p(1); }", "U<A>()"),
        ("lambda-in-variable", "template <class T> constexpr int U = [](int) requires CL { return 1; }(1);", "U<A>"),
        ("explicit-specialization", "template <class P> struct U { template <class T> requires CL int g(T) { return 0; } }; template <> template <class T> requires CL int U<int>::g(T) { return 1; }", "U<int>{}.g(A{})"),
        ("ctor-guide", "template <class T> struct U { static T t(); constexpr U(T) requires CL {} };", "sizeof(U(A{}))"),
        ("body", "template <class T> constexpr int U() { return CX; }", "U<A>()"),
    ];
    for (hn, h, used) in holders {
        for (cn, c) in clauses {
            if cn == "this" && true { continue; }
            let u = |a: &str| used.replace('A', a);
            let src = format!("{TYPES}{}\n}}\nusing namespace legacy;\nauto r1 = {};\nauto r2 = {};\n", h.replace("CX", if c.starts_with("requires") { "1" } else { c }).replace("CL", c), u("legacy::Y"), u("legacy::N")).replace("using namespace legacy;\n", "using legacy::U;\n");
            for compat in [22u8, 19] {
                let src = src.replace("/*S*/", "     ");
                let needle = if c.contains("f(x)") { "f(x)" } else if c.contains("this") { "f(this" } else { "f(T{})" };
                probe(compat, &format!("{hn}/{cn} site-moves"), &src, needle, true, "legacy");
                probe(compat, &format!("{hn}/{cn} callee-moves"), &src, needle, false, "modern");
            }
        }
    }
}
