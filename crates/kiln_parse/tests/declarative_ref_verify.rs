//! The end-of-TU verifier joins independent declaration and written-reference tables.

#![forbid(unsafe_code)]

use std::sync::Arc;

use kiln_ast::written_refs::QualLink;
use kiln_diag::{DiagEngine, DiagId, DiagOptions, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::Sema;
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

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
