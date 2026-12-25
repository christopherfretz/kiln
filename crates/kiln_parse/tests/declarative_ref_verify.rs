//! The end-of-TU verifier joins independent declaration and written-reference tables.

#![forbid(unsafe_code)]

use std::sync::Arc;

use kiln_ast::written_refs::QualLink;
use kiln_diag::{DiagEngine, DiagId, DiagOptions, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::Sema;
use kiln_sema::target::{Arch, Target};
use kiln_source::symbol::Interner;
use kiln_source::{Loc, SourceManager};

#[test]
fn verifies_each_declarative_occurrence() {
    let source = "namespace n {
    struct C { int f(); ~C(); struct Inner; };
    template<class T> struct S { static int value; };
    template<class T> int S<T>::value = 7;
    template<class T> void fn(T) {}
}
namespace a = n;
int a::C::f() { return 1; }
n::C::~C() {}
struct a::C::Inner {};
template<> struct n::S<int> {};
extern template struct a::S<char>; template struct n::S<char>;
namespace n { extern template struct S<short>; template struct S<short>; }
template<class T> struct Global {};
extern template struct ::Global<long>; template struct Global<long>;
extern template void a::fn<int>(int); template void n::fn<int>(int);
struct Friend { friend int n::C::f(); friend struct a::C; };
using n::fn;
struct FriendCandidate { struct X {}; };
template<class T> struct WithFriend { friend struct T::X; };
WithFriend<FriendCandidate> with_friend;
";
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", source.to_owned()).unwrap();
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions {
        written_refs: true,
        decl_extents: true,
        verify_written_refs: true,
        ..ParseOptions::default()
    };
    let target = Target::for_arch(Arch::X86_64);
    let tu =
        parse_tu(&sm, &interner, file, &engine, target.clone(), &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "{:#?}", sink.diagnostics());

    let refs = &tu.ast.written_refs;
    let rows: Vec<_> = refs
        .iter()
        .filter(|(_, r)| r.role.supports_declared())
        .map(|(id, r)| {
            let d = refs.declared(id).expect("declarative row has an owner");
            (d, sm.line_col(refs.name_lo(id)).unwrap().line, r.qualifier.link())
        })
        .collect();
    for line in [12, 13, 15, 16] {
        let same_directive_key: Vec<_> = rows.iter().filter(|(_, l, _)| *l == line).collect();
        let [left, right] = same_directive_key.as_slice() else {
            panic!("two distinct directives on line {line}: {same_directive_key:?}");
        };
        assert_ne!(left.0, right.0, "line {line}: each directive owns its own DeclId");
        assert_eq!(
            tu.ast.first(left.0),
            tu.ast.first(right.0),
            "line {line}: both directives target the same specialization"
        );
    }
    assert!(rows.iter().any(|(_, line, q)| *line == 15 && *q == QualLink::Global));
    assert!(rows.iter().any(|(_, line, q)| *line == 15 && *q == QualLink::None));
    let [(friend, _, QualLink::Entry(_))] =
        rows.iter().filter(|(_, line, _)| *line == 20).copied().collect::<Vec<_>>()[..]
    else {
        panic!("exactly one source-written dependent friend: {rows:?}");
    };
    assert_eq!(tu.ast.decls.get(friend).kind(), kiln_ast::decl::DeclKind::Friend);

    let mut sema = Sema::new(tu.ast, &engine, target.types);
    let tu = sema.ast.tu;
    let refs = &mut sema.ast.written_refs;
    let (id, row) = refs
        .iter()
        .find(|(_, r)| r.role.supports_declared() && sm.line_col(r.range.lo).unwrap().line == 12)
        .map(|(id, r)| (id, *r))
        .unwrap();
    let owner = refs.declared(id).unwrap();
    let duplicate = refs.push(row).unwrap();
    refs.set_declared(duplicate, owner);
    let (id, link) = {
        let mut instantiations = refs.iter().filter(|(_, r)| {
            r.role.supports_declared() && sm.line_col(r.range.lo).unwrap().line == 16
        });
        let (id, _) = instantiations.next().unwrap();
        let (_, second) = instantiations.next().unwrap();
        (id, second.qualifier.link())
    };
    let QualLink::Entry(qualifier) = link else { panic!("expected qualified name") };
    let flags = refs.get(qualifier).flags;
    refs.set_target(qualifier, Some(tu), None, flags);
    refs.set_declared(id, tu);
    sema.report_written_ref_faults();
    let faults: Vec<_> = sink
        .take()
        .into_iter()
        .filter(|d| d.id == Some(DiagId::drv_verify_written_refs))
        .map(|d| (sm.line_col(d.span.lo).unwrap().line, d.message))
        .collect();
    assert_eq!(faults.len(), 3, "{faults:?}");
    assert!(faults.iter().any(|(l, m)| *l == 12 && m.contains("exactly one")));
    assert!(faults.iter().any(|(l, m)| *l == 16 && m.contains("wrong written declaration")));
    assert!(faults.iter().any(|(l, m)| *l == 16 && m.contains("wrong last nested-name-specifier")));
}

#[test]
fn verifies_enclosing_extent_contains_written_ref() {
    let source = "\
template <class T> struct A { template <class U> int operator[](U) { return 1; } };
template int A<long>::operator[]<int>(int);
template int A<short>::operator[]<int>(int);
struct Other { int x; };
";
    let sm = SourceManager::new();
    let file = sm.add_virtual("enclosing.cpp", source.to_owned()).unwrap();
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions {
        std: kiln_lex::Std::Cxx20,
        written_refs: true,
        decl_extents: true,
        verify_written_refs: true,
        ..ParseOptions::default()
    };
    let target = Target::for_arch(Arch::X86_64);
    let tu =
        parse_tu(&sm, &interner, file, &engine, target.clone(), &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "{:#?}", sink.diagnostics());

    let mut sema = Sema::new(tu.ast, &engine, target.types);
    let implicit_spec = sema
        .ast
        .decls
        .ids()
        .find(|&d| {
            sema.ast.spec_info(d).is_some_and(|(_, i)| {
                i.kind == kiln_ast::templates::SpecKind::ImplicitInstantiation
            }) && sema.ast.decl_extents.rows_of(d).next().is_none()
        })
        .expect("implicit class template instantiation A<long>");
    let other_struct = sema
        .ast
        .decls
        .ids()
        .find(|&d| {
            sema.ast.decls.get(d).kind() == kiln_ast::decl::DeclKind::CXXRecord
                && sema.ast.decl_extents.rows_of(d).next().is_some()
                && sm.line_col(sema.ast.decls.get(d).loc()).unwrap().line == 4
        })
        .expect("struct Other on line 4");

    let nns_line2 = sema
        .ast
        .written_refs
        .iter()
        .find(|(_, r)| sm.line_col(r.range.lo).unwrap().line == 2 && !r.role.supports_declared())
        .map(|(_, r)| *r)
        .expect("nns row on line 2");
    let nns_line3 = sema
        .ast
        .written_refs
        .iter()
        .find(|(_, r)| sm.line_col(r.range.lo).unwrap().line == 3 && !r.role.supports_declared())
        .map(|(_, r)| *r)
        .expect("nns row on line 3");

    // 1. Row enclosed by an implicit instantiation (no own extent).
    let mut bad_implicit = nns_line2;
    bad_implicit.enclosing = Some(implicit_spec);
    sema.ast.written_refs.push(bad_implicit).unwrap();

    // 2. Row enclosed by an unrelated declaration whose extent does not contain it.
    let mut bad_outside = nns_line3;
    bad_outside.enclosing = Some(other_struct);
    sema.ast.written_refs.push(bad_outside).unwrap();

    sema.report_written_ref_faults();
    let faults: Vec<_> = sink
        .take()
        .into_iter()
        .filter(|d| d.id == Some(DiagId::drv_verify_written_refs))
        .map(|d| (sm.line_col(d.span.lo).unwrap().line, d.message))
        .collect();
    assert_eq!(faults.len(), 2, "{faults:?}");
    assert!(faults.iter().any(|(l, m)| *l == 2 && m.contains("implicit instantiation")));
    assert!(
        faults.iter().any(|(l, m)| *l == 3 && m.contains("lies outside enclosing declaration"))
    );
}

/// `(<, >, first entry, end)` of an argument list.
type ArgListAngles = (Loc, Loc, u32, u32);

/// The argument-list span faults, as the line of the main file (of the
/// `#include` for one in the header) and the column, after `break_spans`
/// changed the lists.
fn arg_list_span_faults(
    main: &str,
    break_spans: impl FnOnce(&[ArgListAngles]) -> Vec<ArgListAngles>,
) -> Vec<(u32, u32)> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kiln-arg-spans-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("g.h"), "template <class T> void f(B<typename T::type>);\n").unwrap();
    std::fs::write(dir.join("close.h"), "> x);\n").unwrap();

    let sm = SourceManager::new();
    let file = sm.add_virtual("main.cpp", main.to_owned()).unwrap();
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions {
        std: kiln_lex::Std::Cxx20,
        written_refs: true,
        verify_written_refs: true,
        ..ParseOptions::default()
    };
    let mut ppo = kiln_pp::PpOptions::new(opts.std);
    ppo.parser_pragmas = true;
    let mut pp = kiln_pp::Preprocessor::new(&sm, &engine, &interner, ppo);
    let mut fs = kiln_pp::RealFs::new();
    let quoted = kiln_pp::DirGroup::Quoted;
    let dirs = [kiln_pp::SearchDirSpec::new(dir.display().to_string(), quoted)];
    let list = kiln_pp::SearchList::build(&dirs, true, &mut fs);
    pp.set_include_resolver(Box::new(kiln_pp::HeaderSearch::new(fs, list)));
    pp.enter_main_file(file);
    let target = Target::for_arch(Arch::X86_64);
    let (tu, _) = kiln_parse::parse_preprocessed(
        pp,
        Arc::clone(&interner),
        &engine,
        target.clone(),
        &opts,
        ConstexprLimits::default(),
    );
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(engine.error_count(), 0, "{:#?}", sink.diagnostics());

    let mut sema = Sema::new(tu.ast, &engine, target.types);
    let refs = &mut sema.ast.written_refs;
    let lists = break_spans(refs.arg_list_angles());
    refs.enable_arg_list_verify(true);
    for (l, r, lo, hi) in lists {
        refs.note_arg_list(l, lo, hi, l, r);
    }
    sema.report_written_ref_faults();
    sink.take()
        .into_iter()
        .filter(|d| d.id == Some(DiagId::drv_verify_written_refs))
        .map(|d| {
            assert!(d.message.contains("lies outside recorded arg-list span"), "{d:?}");
            let included = sm.include_loc(d.span.lo);
            let line_at = if included.is_valid() { included } else { d.span.lo };
            let col = sm.line_col(d.span.lo).unwrap().col;
            (sm.line_col(line_at).unwrap().line, col)
        })
        .collect()
}

/// `lists` with a span that ends before the name in list `i`.
fn short(lists: &[ArgListAngles], i: usize) -> Vec<ArgListAngles> {
    let mut lists = lists.to_vec();
    lists[i].3 = lists[i].2 + 1;
    lists
}

/// Two inclusions of one header have the same bytes and different names
/// (WP-6375, spec/ast.md §18.19 "Verify"): the argument-list span check
/// compares a list with the names of its own inclusion only, and still
/// reports a wrong span in either one, also when the span is right for the
/// other inclusion.
#[test]
fn argument_list_spans_are_checked_per_inclusion() {
    let once = "template <class> struct B;\n#include \"g.h\"\n";
    let twice = "template <class> struct B;\n#include \"g.h\"\n#include \"g.h\"\n";
    assert_eq!(arg_list_span_faults(once, <[_]>::to_vec), []);
    assert_eq!(arg_list_span_faults(twice, <[_]>::to_vec), []);

    // A span that ends before the name.
    assert_eq!(arg_list_span_faults(once, |l| short(l, 0)), [(2, 41)]);
    assert_eq!(arg_list_span_faults(twice, |l| short(l, 0)), [(2, 41)]);
    assert_eq!(arg_list_span_faults(twice, |l| short(l, 1)), [(3, 41)]);

    // The other inclusion's span: right by file and offset, wrong here.
    let with_span_of = |lists: &[ArgListAngles], i: usize, of: usize| {
        let [_, _] = lists else { panic!("one list per inclusion: {lists:?}") };
        let mut broken = lists.to_vec();
        (broken[i].2, broken[i].3) = (lists[of].2, lists[of].3);
        broken
    };
    assert_eq!(arg_list_span_faults(twice, |l| with_span_of(l, 0, 1)), [(2, 41)]);
    assert_eq!(arg_list_span_faults(twice, |l| with_span_of(l, 1, 0)), [(3, 41)]);

    // A list whose `>` is in another inclusion has no range of locations: the
    // name in `g` is between the angles by location, and not in the list.
    let split = "template <class> struct B;\n\
        template <class T> void f(B<typename T::type\n\
        #include \"close.h\"\n\
        template <class T> void g(typename T::other);\n";
    assert_eq!(arg_list_span_faults(split, <[_]>::to_vec), []);

    // A member function's body is parsed after the class, so the entries are
    // not in the order of their locations.
    let late = "template <class> struct B;\n\
        template <class T> struct S {\n\
        void m() { B<typename T::type> *p; }\n\
        B<typename T::type> *q;\n\
        B<typename T::type> *r;\n\
        };\n";
    assert_eq!(arg_list_span_faults(late, <[_]>::to_vec), []);
    let mut seen: Vec<_> = (0..3).map(|i| arg_list_span_faults(late, |l| short(l, i))).collect();
    seen.sort_unstable();
    assert_eq!(seen, [[(3, 26)], [(4, 15)], [(5, 15)]]);
}

/// The argument-list span check reports every dependent name that a wrong
/// span leaves out. It leaves out a list written in a macro body: its angles
/// are in one expansion, and the names there have no file location (WP-6375).
#[test]
fn argument_list_span_check_covers_every_name_in_a_file() {
    let two = "template <class...> struct B;\n\
        template <class T> void f(B<typename T::a, typename T::b>);\n";
    let past_the_end = |lists: &[ArgListAngles]| {
        let &[(l, r, _, hi)] = lists else { panic!("one list: {lists:?}") };
        vec![(l, r, hi, hi + 1)]
    };
    assert_eq!(arg_list_span_faults(two, <[_]>::to_vec), []);
    assert_eq!(arg_list_span_faults(two, past_the_end), [(2, 41), (2, 56)]);

    let in_macro = "#define M B<typename T::type>\n\
        template <class...> struct B;\n\
        template <class T> void f(M);\n";
    assert_eq!(arg_list_span_faults(in_macro, |l| short(l, 0)), []);
}
