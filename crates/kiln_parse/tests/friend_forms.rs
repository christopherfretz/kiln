//! A friend's written form (spec/ast.md §23, WP-3164): each friend with
//! written parts (a qualified declarator-id, a template-id, a special
//! member, a qualified class friend with an own head) has a `FriendForm`
//! row holding the qualifier and template arguments as written, its own
//! heads and requires-clause, and its entity ([class.friend],
//! [temp.friend]). Two sides differing only in an instantiation-dependent
//! expression ([temp.res.general]/6) give different rows, though their
//! targets are the same. The tests note the class-key lookup where GCC
//! follows the innermost namespace limit and clang++-19/22 diverge.

use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::decl::{ConstexprKind, DeclFlags, DeclKind, FriendTarget};
use kiln_ast::dump::AstNames;
use kiln_ast::friend_form::{
    FriendDeclSpecBits, FriendFormAnswer, FriendFormFlags, FriendFormKind,
};
use kiln_ast::ids::DeclId;
use kiln_ast::types::TypeNames;
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// What one parse gives: the row dump and the error messages.
struct Parsed {
    /// `Ast::dump_friend_forms`.
    dump: String,
    errors: Vec<String>,
}

/// Parses `src` (written references recorded when `refs`) and runs
/// `check` on the unit.
fn parse_with<R>(
    src: &str,
    refs: bool,
    check: impl FnOnce(&Ast, &SourceManager) -> R,
) -> (Parsed, R) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { written_refs: refs, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    let errors =
        sink.take().iter().filter(|d| d.level >= Level::Error).map(|d| d.message.clone()).collect();
    let dump = tu.ast.dump_friend_forms(&sm, Some(file));
    let r = check(&tu.ast, &sm);
    (Parsed { dump, errors }, r)
}

fn parse(src: &str) -> Parsed {
    parse_with(src, false, |_, _| ()).0
}

fn clean(src: &str) -> String {
    let p = parse(src);
    assert!(p.errors.is_empty(), "{:?}\n{src}", p.errors);
    p.dump
}

fn name(ast: &Ast, d: DeclId) -> String {
    let mut s = String::new();
    AstNames::new(ast).write_decl_name(d, true, &mut s);
    s
}

/// The design's reproducers (1)-(5), with `E` the instantiation-dependent
/// argument.
fn reproducers(e: &str) -> String {
    format!(
        "template <int N> struct Bq {{ void g(); struct Y {{}}; template <int M> void t(); }};\n\
         int f(...);\n\
         template <int U> void h();\n\
         template <class T> struct S {{\n\
           friend void Bq<{e}>::g();\n\
           friend struct Bq<{e}>::Y;\n\
           friend void h<{e}>();\n\
           friend void Bq<8>::t<{e}>();\n\
           friend void Bq<sizeof(T)>::g();\n\
         }};\n\
         S<int> s;\n"
    )
}

#[test]
fn design_reproducers_golden() {
    let got = clean(&reproducers("sizeof(sizeof(f(T())))"));
    let want = "5:41 FriendForm function qualifier 'Bq<sizeof (sizeof (f(T())))>::' name 'g'@5:41\n\
                7:13 FriendForm specialization name 'h'@7:13 args <sizeof (sizeof (f(T())))> entity h@3:23 found [h@3:23]\n\
                8:20 FriendForm specialization qualifier 'Bq<8>::' name 't'@8:20 args <sizeof (sizeof (f(T())))> entity Bq<8>::t@1:75 found [Bq<8>::t@1:75]\n\
                9:28 FriendForm function qualifier 'Bq<sizeof(T)>::' name 'g'@9:28 entity Bq::g@1:35 found [Bq::g@1:35] dependent found-complete\n";
    assert_eq!(got, want);
}

/// (1)-(4): the two sides' targets are the same (`Bq<8>::g`, `Bq<8>::Y`,
/// the type `void ()`), their rows are not.
#[test]
fn instantiation_dependent_sides_differ() {
    let a = clean(&reproducers("sizeof(sizeof(f(T())))"));
    let b = clean(&reproducers("sizeof(long)"));
    let (la, lb): (Vec<_>, Vec<_>) = (a.lines().collect(), b.lines().collect());
    assert_eq!(la.len(), lb.len());
    // (1), (3), (4) differ in their row.
    for i in 0..3 {
        assert_ne!(la[i], lb[i], "row {i}");
    }
    // (5) is the same on both sides.
    assert_eq!(la[3], lb[3]);
    // (2) is a class friend: its type keeps the qualifier as written.
    let class_ty = |src: &str| {
        parse_with(src, false, |ast, _| {
            let names = AstNames::new(ast);
            ast.decls
                .ids()
                .filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend)
                .find_map(|d| match ast.decls.friend_target(d) {
                    FriendTarget::Type { ty, .. } if !ast.types.is_function(ty) => {
                        let o = kiln_ast::types::PrintOptions::default();
                        Some(kiln_ast::types::print_type(&ast.types, &names, ty, o))
                    }
                    _ => None,
                })
                .unwrap()
        })
        .1
    };
    assert_eq!(
        class_ty(&reproducers("sizeof(sizeof(f(T())))")),
        "struct Bq<sizeof (sizeof (f(T())))>::Y"
    );
    assert_eq!(class_ty(&reproducers("sizeof(long)")), "struct Bq<sizeof(long)>::Y");
}

const SPECIAL: &str = "template <class T> void h(T);\n\
                       template <class T> struct Z { Z(); ~Z(); operator int(); };\n\
                       struct P { void g(); };\n\
                       namespace N { void k(); }\n\
                       template <class T> struct A { void f(); struct In {}; };\n\
                       template <class T> struct S {\n\
                         friend void h<>(T);\n\
                         friend void h<int>(int);\n\
                         friend Z<T>::Z();\n\
                         friend Z<T>::~Z();\n\
                         friend Z<T>::operator int();\n\
                         friend void ::N::k();\n\
                         template <class U> friend void A<U>::f();\n\
                         template <class U> friend class A<U>::In;\n\
                         friend class A<T>::In;\n\
                         friend struct ::P;\n\
                       };\n\
                       struct Q { friend void N::k(); friend void P::g(); friend void h<long>(long); };\n";

/// Special members, [temp.friend]/5 friends (`-Wunsupported-friend`:
/// `UNSUPPORTED`), `::` and a non-templated class.
#[test]
fn special_members_and_every_spec_friends() {
    let got = clean(SPECIAL);
    let want = "7:13 FriendForm specialization name 'h'@7:13 args <> entity h@1:25 found [h@1:25] dependent\n\
                8:13 FriendForm specialization name 'h'@8:13 args <int> entity h@1:25 found [h@1:25]\n\
                9:14 FriendForm constructor qualifier 'Z<T>::' name 'Z<T>'@9:14 entity Z::Z<T>@2:31 dependent\n\
                10:14 FriendForm destructor qualifier 'Z<T>::' name '~Z<T>'@10:14 entity Z::~Z<T>@2:36 dependent\n\
                11:14 FriendForm conversion qualifier 'Z<T>::' name 'operator int'@11:14 entity Z::operator int@2:42 dependent\n\
                12:18 FriendForm function qualifier '::N::' name 'k'@12:18 global\n\
                13:38 FriendForm function qualifier 'A<U>::' name 'f'@13:38 heads 1 entity A::f@5:36 found [A::f@5:36] every-spec dependent unsupported found-complete\n\
                14:27 FriendForm class qualifier 'A<U>::' name 'In'@14:39 heads 1 every-spec dependent unsupported\n\
                18:27 FriendForm function qualifier 'N::' name 'k'@18:27\n\
                18:47 FriendForm function qualifier 'P::' name 'g'@18:47\n\
                18:64 FriendForm specialization name 'h'@18:64 args <long> found [h@1:25]\n";
    assert_eq!(got, want);
}

/// §23.4 through the API: kinds, flags, `Some(EMPTY)` for `h<>`, `None`
/// without a template-id, `entity()` the target when it is a `Decl`,
/// and no row for `friend class A<T>::In;` / `friend struct ::P;`.
#[test]
fn api_view() {
    let (p, ()) = parse_with(SPECIAL, false, |ast, _| {
        let mut kinds = Vec::new();
        for d in ast.decls.ids().filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend) {
            match ast.friend_form(d) {
                FriendFormAnswer::Row(v) => {
                    kinds.push(v.kind());
                    if v.kind() == FriendFormKind::Specialization
                        && v.flags().contains(FriendFormFlags::DEPENDENT)
                    {
                        assert_eq!(v.args().map(|a| ast.types.args(a).len()), Some(0));
                    }
                    if v.kind() == FriendFormKind::Function {
                        assert!(v.args().is_none());
                    }
                    if let FriendTarget::Decl(t) = ast.decls.friend_target(d) {
                        assert_eq!(v.entity(), Some(t));
                    }
                }
                FriendFormAnswer::None => {
                    // Only the class friends without an own head.
                    assert!(
                        matches!(ast.decls.friend_target(d), FriendTarget::Type { ty, .. } if !ast.types.is_function(ty))
                    );
                }
                FriendFormAnswer::NotCarried => panic!("not from an image"),
            }
        }
        assert!(kinds.contains(&FriendFormKind::Constructor));
        assert!(kinds.contains(&FriendFormKind::Class));
    });
    assert!(p.errors.is_empty(), "{:?}", p.errors);
}

/// The instantiated friend `friend void h<>(T);` in `S<int>` befriends
/// `h<int>` itself and has no row (§23.1).
#[test]
fn instantiated_friend_targets_the_entity() {
    let src = format!("{SPECIAL}S<int> s;\n");
    let p = parse_with(&src, false, |ast, _| {
        let mut targets = Vec::new();
        for d in ast.decls.ids().filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend) {
            let ctx = ast.decls.get(d).ctx().unwrap();
            if ast.spec_info(ctx).is_none() {
                continue;
            }
            if let FriendTarget::Decl(t) = ast.decls.friend_target(d)
                && ast.decls.get(t).kind() == DeclKind::Function
                && ast.spec_info(t).is_some()
            {
                assert!(matches!(ast.friend_form(d), FriendFormAnswer::None), "{}", name(ast, t));
                let mut s = String::new();
                AstNames::new(ast).write_decl_name(t, true, &mut s);
                if let Some((_, i)) = ast.spec_info(t) {
                    let mut a = String::new();
                    kiln_ast::types::write_arg_list(
                        &ast.types,
                        &AstNames::new(ast),
                        i.args,
                        &mut a,
                    );
                    s.push_str(&a);
                }
                targets.push(s);
            }
        }
        targets
    });
    assert!(p.0.errors.is_empty(), "{:?}", p.0.errors);
    assert!(p.1.iter().any(|t| t == "h<int>"), "{:?}", p.1);
}

/// A friend template with a requires-clause: its head reaches the
/// parameters and the clause; two heads differing only in the
/// constraint give different rows.
#[test]
fn heads_with_constraints() {
    let src = |c: &str| {
        format!(
            "template <class U> concept C = true;\n\
             template <class U> concept D = true;\n\
             namespace N {{ template <class U> requires {c}<U> void f(U); }}\n\
             template <class T> struct S {{\n\
               template <class U> requires {c}<U> friend void N::f(U);\n\
             }};\n\
             S<int> s;\n"
        )
    };
    let head = |c: &str| {
        parse_with(&src(c), false, |ast, _| {
            let fd = ast.decls.friend_forms().next().expect("a row").0;
            let FriendFormAnswer::Row(v) = ast.friend_form(fd) else { panic!() };
            assert_eq!(v.heads().len(), 1);
            let h = v.head().expect("its own head");
            let params: Vec<DeclId> = v.head_params(h).collect();
            assert_eq!(params.len(), 1);
            assert!(name(ast, params[0]).ends_with('U'));
            let req = v.head_requires(h).expect("the head's requires-clause");
            let mut s = String::new();
            AstNames::new(ast).write_expr(req, &mut s);
            s
        })
    };
    let (pc, c) = head("C");
    let (pd, d) = head("D");
    assert!(pc.errors.is_empty() && pd.errors.is_empty(), "{:?} {:?}", pc.errors, pd.errors);
    assert!(c.starts_with("C<"), "{c}");
    assert!(d.starts_with("D<"), "{d}");
    assert_ne!(c, d);
}

/// A trailing requires-clause on a friend function template naming only
/// its own parameters ([temp.friend]/9 allows it in a declaration).
#[test]
fn trailing_requires() {
    let src = "template <class U> concept C = true;\n\
               namespace N { template <class U> void f(U) requires C<U>; }\n\
               template <class T> struct S {\n\
                 template <class U> friend void N::f(U) requires C<U>;\n\
               };\n";
    let (p, has) = parse_with(src, false, |ast, _| {
        let fd = ast.decls.friend_forms().next().expect("a row").0;
        let FriendFormAnswer::Row(v) = ast.friend_form(fd) else { panic!() };
        v.requires().is_some()
    });
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    assert!(has);
    assert!(p.dump.contains(" requires"), "{}", p.dump);
}

/// `Bq<8>::template t<1>`: `TEMPLATE_KW`.
#[test]
fn template_keyword() {
    let got = clean(
        "template <int N> struct Bq { template <int M> void t(); };\n\
         struct S { friend void Bq<8>::template t<1>(); };\n",
    );
    assert_eq!(
        got,
        "2:40 FriendForm specialization qualifier 'Bq<8>::' name 't'@2:40 args <1> found [Bq<8>::t@1:52] template\n"
    );
}

/// §23.3: the written-reference entry at a row's `name_loc` has the row's
/// entity (the candidate of a `DEPENDENT` row, then `DEPENDENT` itself).
#[test]
fn written_refs_agree_with_rows() {
    let src = format!(
        "{}{SPECIAL}",
        reproducers("sizeof(sizeof(f(T())))")
            .replace("S<int> s;\n", "")
            .replace("struct S", "struct S0")
    );
    let (p, checked) = parse_with(&src, true, |ast, sm| {
        let refs = &ast.written_refs;
        let mut checked = 0;
        for (fd, r) in ast.decls.friend_forms() {
            let at = sm.spelling_loc(r.name_loc);
            let entry = refs.iter().find(|(_, e)| e.range.lo == at).map(|(_, e)| *e);
            let Some(e) = entry else { continue };
            let FriendFormAnswer::Row(v) = ast.friend_form(fd) else { panic!() };
            let want = match (r.entity, ast.decls.friend_target(fd)) {
                (Some(x), _) => Some(ast.first(x)),
                (None, FriendTarget::Decl(_)) => continue,
                (None, FriendTarget::Type { .. }) => None,
            };
            assert_eq!(e.entity, want, "{:?} at {:?}", r.kind, sm.line_col(at));
            let dep = e.flags & kiln_ast::written_refs::REF_DEPENDENT != 0;
            if v.flags().contains(FriendFormFlags::DEPENDENT) {
                assert!(dep, "the entry of a dependent row is dependent");
            }
            checked += 1;
        }
        checked
    });
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    assert!(checked >= 6, "{checked}");
}

/// §23.2.1 (WP-3723): a qualified friend class template-id keeps its written
/// qualifier in its `FriendTarget::Type`, both outside and inside a class
/// template (pattern and instantiation), alongside `friend typename
/// T::template X<int>;`, `friend struct T::template X<int>;`, and C++11
/// tagless `friend m::Y;` / `friend m::X<int>;`.
#[test]
fn qualified_friend_class_template_id_and_types() {
    let src = "namespace m {\n\
                 template <class T> struct X {};\n\
                 struct Y {};\n\
               }\n\
               struct Outer {\n\
                 template <class U> struct X {};\n\
               };\n\
               struct Plain {\n\
                 friend struct m::X<int>;\n\
                 friend class m::template X<int>;\n\
                 friend m::Y;\n\
                 friend m::X<int>;\n\
               };\n\
               template <class T> struct Tmpl {\n\
                 friend class m::X<int>;\n\
                 friend class m::X<T>;\n\
                 friend typename T::template X<int>;\n\
                 friend struct T::template X<int>;\n\
                 friend m::Y;\n\
                 friend m::X<T>;\n\
               };\n\
               Tmpl<Outer> inst;\n";
    let (p, (plain, pat, spec)) = parse_with(src, false, |ast, _| {
        let names = AstNames::new(ast);
        let o = kiln_ast::types::PrintOptions::default();
        let friend_tys = |cls: DeclId| -> Vec<String> {
            ast.decls
                .members(cls)
                .filter(|&m| ast.decls.get(m).kind() == DeclKind::Friend)
                .map(|m| match ast.decls.friend_target(m) {
                    FriendTarget::Type { ty, .. } => {
                        kiln_ast::types::print_type(&ast.types, &names, ty, o)
                    }
                    FriendTarget::Decl(d) => panic!("unexpected Decl friend {}", name(ast, d)),
                })
                .collect()
        };
        let mut plain = Vec::new();
        let mut pat = Vec::new();
        let mut spec = Vec::new();
        for d in ast.decls.ids() {
            if ast.decls.get(d).kind() != DeclKind::CXXRecord || ast.definition(d) != Some(d) {
                continue;
            }
            let Some(sym) = ast.decls.get(d).name().as_ident() else { continue };
            match ast.symbols().as_str(sym) {
                "Plain" => plain = friend_tys(d),
                "Tmpl" if ast.spec_info(d).is_none() => pat = friend_tys(d),
                "Tmpl" => spec = friend_tys(d),
                _ => {}
            }
        }
        (plain, pat, spec)
    });
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    assert_eq!(plain, vec!["struct m::X<int>", "class m::X<int>", "m::Y", "m::X<int>",]);
    assert_eq!(
        pat,
        vec![
            "class m::X<int>",
            "class m::X<T>",
            "typename T::template X<int>",
            "struct T::template X<int>",
            "m::Y",
            "m::X<T>",
        ]
    );
    assert_eq!(
        spec,
        vec![
            "class m::X<int>",
            "class m::X<Outer>",
            "typename Outer::template X<int>",
            "struct Outer::template X<int>",
            "m::Y",
            "m::X<Outer>",
        ]
    );
}

/// §23.1 (WP-3737): an unqualified friend class template naming an enclosing
/// member template records a `FriendFormKind::Class` row with `qualifier: None`
/// and its own `heads` (non-template and template alike).
#[test]
fn enclosing_member_friend_class_template_row() {
    let src = "template <class T> concept C = true;\n\
               struct O {\n\
                 template <class U> requires C<U> struct In;\n\
                 struct S {\n\
                   template <class V> requires C<V> friend struct In;\n\
                 };\n\
               };\n\
               template <class T> struct TO {\n\
                 template <bool B> class sentinel;\n\
                 class iter {\n\
                   template <bool C> friend class sentinel;\n\
                 };\n\
               };\n\
               TO<int>::iter it;\n";
    let (p, (param_names, has_req)) = parse_with(src, false, |ast, _| {
        let mut param_names = Vec::new();
        let mut has_req = Vec::new();
        for (fd, _) in ast.decls.friend_forms() {
            let FriendFormAnswer::Row(v) = ast.friend_form(fd) else { panic!() };
            assert_eq!(v.kind(), FriendFormKind::Class);
            assert_eq!(v.qualifier(), None);
            assert_eq!(v.heads().len(), 1);
            let h = v.head().expect("friend's own head");
            let params: Vec<DeclId> = v.head_params(h).collect();
            assert_eq!(params.len(), 1);
            param_names.push(name(ast, params[0]));
            has_req.push(v.head_requires(h).is_some());
            assert!(v.entity().is_some());
            assert!(!ast.decls.get(fd).has(DeclFlags::INVALID));
        }
        (param_names, has_req)
    });
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    assert_eq!(param_names.len(), 3);
    assert!(param_names[0].ends_with('V'), "{param_names:?}");
    assert!(param_names[1].ends_with('C'), "{param_names:?}");
    assert!(param_names[2].ends_with('C'), "{param_names:?}");
    assert_eq!(has_req, vec![true, false, false]);
    let want = "5:41 FriendForm class name 'In'@5:48 heads 1\n\
                11:26 FriendForm class name 'sentinel'@11:32 heads 1\n\
                11:26 FriendForm class name 'sentinel'@11:32 heads 1\n";
    assert_eq!(p.dump, want);
}

/// §23.1 (WP-3733, WP-3737): an ill-formed qualified or enclosing-member
/// friend class template (head or requires-clause mismatch) keeps its
/// `FriendForm` row (with its written `heads`) and marks the `Friend`
/// declaration invalid.
#[test]
fn ill_formed_friend_class_template_row() {
    let src = "namespace N { template <class U> class X; }\n\
               struct O {\n\
                 template <class U> struct In;\n\
                 struct S {\n\
                   template <int U> friend class N::X;\n\
                   template <int U> friend struct In;\n\
                 };\n\
               };\n";
    let (p, rows) = parse_with(src, false, |ast, _| {
        let mut rows = Vec::new();
        for (fd, _) in ast.decls.friend_forms() {
            let FriendFormAnswer::Row(v) = ast.friend_form(fd) else { panic!() };
            rows.push((
                v.kind(),
                v.qualifier().is_some(),
                v.heads().len(),
                ast.decls.get(fd).has(DeclFlags::INVALID),
            ));
        }
        rows
    });
    assert_eq!(p.errors.len(), 2, "{:?}", p.errors);
    assert_eq!(
        rows,
        vec![(FriendFormKind::Class, true, 1, true), (FriendFormKind::Class, false, 1, true),]
    );
}

/// §23.1 (WP-3744): [temp.friend]/5 member friend class templates keep their
/// `FriendForm` rows (`FriendFormKind::Class`, qualifier, both outer and inner
/// `heads`, `EVERY_SPEC | DEPENDENT`) whether valid or ill-formed (both at the
/// declaration and at instantiation), marking ill-formed ones invalid.
#[test]
fn member_friend_class_template_rows() {
    let src = "template <class T> struct O {\n\
                 template <class U> struct In {};\n\
                 template <int N> struct Y {};\n\
               };\n\
               struct Plain {\n\
                 template <class T> template <class V> friend struct O<T>::In;\n\
                 template <class T> template <int V> friend struct O<T>::In;\n\
               };\n\
               template <class W> struct Dep {\n\
                 template <class T> template <W N> friend struct O<T>::Y;\n\
               };\n\
               Dep<int> ok;\n\
               Dep<long> bad;\n";
    let (p, rows) = parse_with(src, false, |ast, _| {
        let mut rows = Vec::new();
        for (fd, _) in ast.decls.friend_forms() {
            let FriendFormAnswer::Row(v) = ast.friend_form(fd) else { panic!() };
            rows.push((
                v.kind(),
                v.qualifier().is_some(),
                v.heads().len(),
                v.has(FriendFormFlags::EVERY_SPEC),
                v.has(FriendFormFlags::DEPENDENT),
                v.has(FriendFormFlags::UNSUPPORTED),
                ast.decls.get(fd).has(DeclFlags::INVALID),
            ));
        }
        rows
    });
    assert_eq!(p.errors.len(), 2, "{:?}", p.errors);
    assert_eq!(
        rows,
        vec![
            // Plain: valid matched member class template (no -Wunsupported-friend).
            (FriendFormKind::Class, true, 2, true, true, false, false),
            // Plain: ill-formed inner head (no -Wunsupported-friend, INVALID).
            (FriendFormKind::Class, true, 2, true, true, false, true),
            // Dep<W> pattern (deferred, emits -Wunsupported-friend).
            (FriendFormKind::Class, true, 2, true, true, true, false),
            // Dep<int> instantiation (valid).
            (FriendFormKind::Class, true, 2, true, true, true, false),
            // Dep<long> instantiation (ill-formed inner head, INVALID).
            (FriendFormKind::Class, true, 2, true, true, true, true),
        ]
    );
}

/// §23.2 (WP-3732): a dependent special-member friend records `constexpr` with
/// its token location on its `FriendForm` row; the same declaration without
/// `constexpr` has none, and after instantiating `S<int>` the pattern row and
/// the matched constructor declaration agree.
#[test]
fn dependent_special_member_constexpr_specifier() {
    let with_cx = "\
template <class T> struct A { struct X { constexpr X(int); }; };
template <class T> struct S { friend constexpr A<T>::X::X(int); };
S<int> s;
";
    let without_cx = "\
template <class T> struct A { struct X { X(int); }; };
template <class T> struct S { friend A<T>::X::X(int); };
S<int> s;
";
    let inspect = |src: &str| {
        parse_with(src, false, |ast, sm| {
            let (fd, _) = ast.decls.friend_forms().next().expect("pattern friend row");
            let FriendFormAnswer::Row(v) = ast.friend_form(fd) else { panic!() };
            assert_eq!(v.kind(), FriendFormKind::Constructor);
            assert!(v.has(FriendFormFlags::DEPENDENT));
            let constexpr_pos = v.constexpr_loc().and_then(|l| sm.line_col(sm.spelling_loc(l)));
            let consteval_pos = v.consteval_loc().and_then(|l| sm.line_col(sm.spelling_loc(l)));
            let inline_pos = v.inline_loc().and_then(|l| sm.line_col(sm.spelling_loc(l)));
            // Find the instantiated `Friend` inside `S<int>` and verify the
            // matched constructor's `constexpr_kind` agrees with the row.
            let mut matched_cx = None;
            for d in ast.decls.ids() {
                if ast.decls.get(d).kind() != DeclKind::Friend {
                    continue;
                }
                let ctx = ast.decls.get(d).ctx().unwrap();
                if ast.spec_info(ctx).is_none() {
                    continue;
                }
                if let FriendTarget::Decl(t) = ast.decls.friend_target(d) {
                    matched_cx = Some(ast.decls.function(t).expect("ctor").spec.constexpr_kind());
                }
            }
            (
                v.decl_specs(),
                v.constexpr_kind(),
                constexpr_pos,
                consteval_pos,
                inline_pos,
                matched_cx,
            )
        })
    };
    let (p1, (specs1, kind1, expr_pos1, eval_pos1, inl_pos1, matched1)) = inspect(with_cx);
    assert!(p1.errors.is_empty(), "{:?}", p1.errors);
    assert_eq!(specs1, FriendDeclSpecBits::CONSTEXPR);
    assert_eq!(kind1, ConstexprKind::Constexpr);
    let lc = expr_pos1.expect("constexpr token loc");
    assert_eq!((lc.line, lc.col), (2, 38));
    assert!(eval_pos1.is_none());
    assert!(inl_pos1.is_none());
    assert_eq!(matched1, Some(ConstexprKind::Constexpr));
    assert!(p1.dump.contains("FriendForm constructor constexpr@2:38 "), "{}", p1.dump);

    let (p2, (specs2, kind2, expr_pos2, eval_pos2, inl_pos2, matched2)) = inspect(without_cx);
    assert!(p2.errors.is_empty(), "{:?}", p2.errors);
    assert_eq!(specs2, FriendDeclSpecBits::NONE);
    assert_eq!(kind2, ConstexprKind::None);
    assert!(expr_pos2.is_none());
    assert!(eval_pos2.is_none());
    assert!(inl_pos2.is_none());
    assert_eq!(matched2, Some(ConstexprKind::None));
    assert!(!p2.dump.contains("constexpr"), "{}", p2.dump);
    assert_ne!(p1.dump, p2.dump);
}

const SPEC_ALL_KINDS_SRC: &str = "\
struct M {
  constexpr int mf1();
  consteval int mf2();
  inline void mf3();
  constexpr inline int mf4();
  constexpr M(int);
  consteval M(double);
  constexpr inline ~M();
  constexpr operator int();
  consteval operator long();
};
template <class T> struct DM {
  constexpr int mf1();
  consteval int mf2();
  constexpr inline int mf3();
  constexpr DM(int);
  consteval DM(double);
  constexpr inline ~DM();
  constexpr operator int();
  consteval operator long();
  struct In {};
};
template <class U> constexpr void sp_cx(U);
template <class U> consteval void sp_ce(U);
template <class U> constexpr inline void sp_ci(U);

struct Plain {
  friend constexpr int f1();
  friend consteval int f2();
  friend inline void f3();
  friend constexpr inline int f4();
  template <class U> friend constexpr U ft1(U);
  template <class U> friend consteval U ft2(U);
  template <class U> friend constexpr inline U ft3(U);
  friend constexpr int M::mf1();
  friend consteval int M::mf2();
  friend inline void M::mf3();
  friend constexpr inline int M::mf4();
  friend constexpr M::M(int);
  friend consteval M::M(double);
  friend constexpr inline M::~M();
  friend constexpr M::operator int();
  friend consteval M::operator long();
  friend constexpr void sp_cx<int>(int);
  friend consteval void sp_ce<int>(int);
};
template <class T> struct Dep {
  friend constexpr int DM<T>::mf1();
  friend consteval int DM<T>::mf2();
  friend constexpr inline int DM<T>::mf3();
  friend constexpr DM<T>::DM(int);
  friend consteval DM<T>::DM(double);
  friend constexpr inline DM<T>::~DM();
  friend constexpr DM<T>::operator int();
  friend consteval DM<T>::operator long();
  friend constexpr inline void sp_ci<T>(T);
  template <class U> friend class DM<U>::In;
};
Dep<int> dep_inst;
";

/// §23.2 (WP-3732): `constexpr`, `consteval`, `inline`, and `constexpr inline`
/// recorded with exact token locations across plain functions, function
/// templates, qualified member functions, function template specializations,
/// and constructors/destructors/conversions of non-dependent and dependent
/// classes; class friends have none.
#[test]
fn friend_decl_specifiers_all_kinds() {
    let (p, rows) = parse_with(SPEC_ALL_KINDS_SRC, false, |ast, sm| {
        let lc = |l: Option<kiln_source::Loc>| {
            l.and_then(|x| sm.line_col(sm.spelling_loc(x))).map(|p| (p.line, p.col))
        };
        let mut out = Vec::new();
        for (fd, _) in ast.decls.friend_forms() {
            let FriendFormAnswer::Row(v) = ast.friend_form(fd) else { panic!() };
            let line = sm.line_col(sm.spelling_loc(ast.decls.get(fd).loc())).unwrap().line;
            out.push((
                line,
                v.kind(),
                v.decl_specs(),
                lc(v.constexpr_loc()),
                lc(v.consteval_loc()),
                lc(v.inline_loc()),
            ));
        }
        // Verify every instantiated friend in `Dep<int>` agrees with its
        // target declaration's constexpr/consteval specifier.
        let mut dep_spec_targets = Vec::new();
        for d in ast.decls.ids() {
            if ast.decls.get(d).kind() != DeclKind::Friend {
                continue;
            }
            let ctx = ast.decls.get(d).ctx().unwrap();
            if ast.spec_info(ctx).is_none() {
                continue;
            }
            if let FriendTarget::Decl(t) = ast.decls.friend_target(d)
                && let Some(f) = ast.decls.function(t)
            {
                dep_spec_targets.push(f.spec.constexpr_kind());
            }
        }
        assert_eq!(dep_spec_targets.len(), 9, "{dep_spec_targets:?}");
        out
    });
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    let cx = FriendDeclSpecBits::CONSTEXPR;
    let ce = FriendDeclSpecBits::CONSTEVAL;
    let inl = FriendDeclSpecBits::INLINE;
    let cxi = cx | inl;
    let want = vec![
        (28, FriendFormKind::Function, cx, Some((28, 10)), None, None),
        (29, FriendFormKind::Function, ce, None, Some((29, 10)), None),
        (30, FriendFormKind::Function, inl, None, None, Some((30, 10))),
        (31, FriendFormKind::Function, cxi, Some((31, 10)), None, Some((31, 20))),
        (32, FriendFormKind::Function, cx, Some((32, 29)), None, None),
        (33, FriendFormKind::Function, ce, None, Some((33, 29)), None),
        (34, FriendFormKind::Function, cxi, Some((34, 29)), None, Some((34, 39))),
        (35, FriendFormKind::Function, cx, Some((35, 10)), None, None),
        (36, FriendFormKind::Function, ce, None, Some((36, 10)), None),
        (37, FriendFormKind::Function, inl, None, None, Some((37, 10))),
        (38, FriendFormKind::Function, cxi, Some((38, 10)), None, Some((38, 20))),
        (39, FriendFormKind::Constructor, cx, Some((39, 10)), None, None),
        (40, FriendFormKind::Constructor, ce, None, Some((40, 10)), None),
        (41, FriendFormKind::Destructor, cxi, Some((41, 10)), None, Some((41, 20))),
        (42, FriendFormKind::Conversion, cx, Some((42, 10)), None, None),
        (43, FriendFormKind::Conversion, ce, None, Some((43, 10)), None),
        (44, FriendFormKind::Specialization, cx, Some((44, 10)), None, None),
        (45, FriendFormKind::Specialization, ce, None, Some((45, 10)), None),
        (48, FriendFormKind::Function, cx, Some((48, 10)), None, None),
        (49, FriendFormKind::Function, ce, None, Some((49, 10)), None),
        (50, FriendFormKind::Function, cxi, Some((50, 10)), None, Some((50, 20))),
        (51, FriendFormKind::Constructor, cx, Some((51, 10)), None, None),
        (52, FriendFormKind::Constructor, ce, None, Some((52, 10)), None),
        (53, FriendFormKind::Destructor, cxi, Some((53, 10)), None, Some((53, 20))),
        (54, FriendFormKind::Conversion, cx, Some((54, 10)), None, None),
        (55, FriendFormKind::Conversion, ce, None, Some((55, 10)), None),
        (56, FriendFormKind::Specialization, cxi, Some((56, 10)), None, Some((56, 20))),
        // Pattern row + `Dep<int>` instantiation's still-DEPENDENT every-spec row.
        (57, FriendFormKind::Class, FriendDeclSpecBits::NONE, None, None, None),
        (57, FriendFormKind::Class, FriendDeclSpecBits::NONE, None, None, None),
    ];
    assert_eq!(rows, want);
    assert!(p.dump.contains("FriendForm function constexpr@28:10 name 'f1'@28:24"), "{}", p.dump);
    assert!(
        p.dump.contains("FriendForm constructor constexpr@51:10 qualifier 'DM<T>::'"),
        "{}",
        p.dump
    );
    assert!(
        p.dump.contains("FriendForm destructor constexpr@53:10 inline@53:20 qualifier 'DM<T>::'"),
        "{}",
        p.dump
    );
    assert!(p.dump.contains("FriendForm class qualifier 'DM<U>::'"), "{}", p.dump);
}

/// Qualified friend declarations targeting a namespace with an inline
/// namespace pick the first matching declaration in first-declaration order,
/// record its `FriendForm` row with the written qualifier (`N::` / `N::C::`),
/// and resolve both `FriendFormView::entity()` and the `written_refs` entry at
/// `name_loc` to that matched entity (WP-3799).
#[test]
fn qualified_friend_inline_namespace_row_and_written_refs() {
    let src = "\
namespace N1 {\n\
  inline namespace I { template<class T> constexpr int peek(const T&); }\n\
  template<class T> constexpr int peek(const T&);\n\
  class S { template<class T> friend constexpr int N1::peek(const T&); };\n\
}\n\
namespace N2 {\n\
  template<class T> constexpr int peek(const T&);\n\
  inline namespace I { template<class T> constexpr int peek(const T&); }\n\
  class S { template<class T> friend constexpr int N2::peek(const T&); };\n\
}\n\
namespace N3 {\n\
  class S;\n\
  inline namespace I { constexpr int peek(const S&); }\n\
  constexpr int peek(const S&);\n\
  class S { friend constexpr int N3::peek(const S&); };\n\
}\n\
namespace N4 {\n\
  class S;\n\
  constexpr int peek(const S&);\n\
  inline namespace I { constexpr int peek(const S&); }\n\
  class S { friend constexpr int N4::peek(const S&); };\n\
}\n\
namespace N5 {\n\
  class S;\n\
  inline namespace I { struct C { constexpr int f(const S&); }; }\n\
  class S { friend constexpr int N5::C::f(const S&); };\n\
}\n\
namespace N6 {\n\
  class S;\n\
  inline namespace I { constexpr int peek(const S&); }\n\
  class S { friend constexpr int N6::peek(const S&); };\n\
}\n\
namespace N7 {\n\
  class S;\n\
  constexpr int peek(const S&);\n\
  class S { friend constexpr int N7::peek(const S&); };\n\
}\n";
    let (p, rows) = parse_with(src, true, |ast, sm| {
        let refs = &ast.written_refs;
        let line_of =
            |d: DeclId| sm.line_col(sm.spelling_loc(ast.decls.get(d).loc())).unwrap().line;
        let mut out = Vec::new();
        for (fd, r) in ast.decls.friend_forms() {
            let FriendFormAnswer::Row(v) = ast.friend_form(fd) else { panic!("expected row") };
            let target = v.entity().expect("matched entity");
            let first = ast.first(target);
            let at = sm.spelling_loc(r.name_loc);
            let wr = refs
                .iter()
                .find(|(_, e)| e.range.lo == at)
                .map(|(_, e)| *e)
                .expect("written_refs entry at friend name_loc");
            assert_eq!(
                wr.entity,
                Some(first),
                "written_refs disagrees with FriendForm at line {}",
                sm.line_col(at).unwrap().line
            );
            let parent = ast
                .decls
                .get(first)
                .ctx()
                .map(|c| {
                    if ast.decls.get(c).kind() == DeclKind::CXXRecord
                        && let Some(ns) = ast.decls.get(c).ctx()
                    {
                        let mut cname = String::new();
                        AstNames::new(ast).write_decl_name(c, false, &mut cname);
                        format!("{}::{cname}", name(ast, ns))
                    } else {
                        name(ast, c)
                    }
                })
                .unwrap_or_default();
            out.push((
                sm.line_col(at).unwrap().line,
                v.kind(),
                v.heads().count(),
                line_of(first),
                parent,
            ));
        }
        out
    });
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    let want = vec![
        // N1: I::peek declared on line 2 before N1::peek on line 3 -> picks N1::I::peek.
        (4, FriendFormKind::Function, 1, 2, "N1::I".to_owned()),
        // N2: N2::peek declared on line 7 before I::peek on line 8 -> picks N2::peek.
        (9, FriendFormKind::Function, 1, 7, "N2".to_owned()),
        // N3: plain I::peek (line 13) before N3::peek (line 14) -> picks N3::I::peek.
        (15, FriendFormKind::Function, 0, 13, "N3::I".to_owned()),
        // N4: plain N4::peek (line 19) before I::peek (line 20) -> picks N4::peek.
        (21, FriendFormKind::Function, 0, 19, "N4".to_owned()),
        // N5: member function of class in inline namespace -> picks N5::I::C::f.
        (26, FriendFormKind::Function, 0, 25, "N5::I::C".to_owned()),
        // N6: only I::peek exists -> picks N6::I::peek.
        (31, FriendFormKind::Function, 0, 30, "N6::I".to_owned()),
        // N7: only N7::peek exists -> picks N7::peek.
        (36, FriendFormKind::Function, 0, 35, "N7".to_owned()),
    ];
    assert_eq!(rows, want);
    assert!(p.dump.contains("qualifier 'N1::' name 'peek'@4:54 heads 1"), "{}", p.dump);
    assert!(p.dump.contains("qualifier 'N2::' name 'peek'@9:54 heads 1"), "{}", p.dump);
    assert!(p.dump.contains("qualifier 'N5::C::' name 'f'@26:39"), "{}", p.dump);
}

/// Qualified friend function templates inside a class template (`friend_fn_candidate`)
/// match candidates across a namespace and its inline namespace set by head and
/// constraints (not pattern function type alone), in first-declaration order.
#[test]
fn qualified_friend_template_class_inline_ns_head_and_constraints() {
    let src = "\
namespace N1 {\n\
  inline namespace I { template<class T> requires (sizeof(T) > 1) void f(int); }\n\
  template<class T> void f(int);\n\
  template<class V> class S { template<class T> friend void N1::f(int); };\n\
}\n\
namespace N2 {\n\
  inline namespace I { template<class T> void f(int); }\n\
  template<class T> requires (sizeof(T) > 1) void f(int);\n\
  template<class V> class S { template<class T> requires (sizeof(T) > 1) friend void N2::f(int); };\n\
}\n\
namespace N3 {\n\
  inline namespace I { template<class T> void peek(const T&); }\n\
  template<class T> void peek(const T&);\n\
  template<class V> class S { template<class T> friend void N3::peek(const T&); };\n\
}\n\
namespace N4 {\n\
  inline namespace I { template<class T> void g(T) requires (sizeof(T) > 1); }\n\
  template<class T> void g(T);\n\
  template<class V> class S { template<class T> friend void N4::g(T); };\n\
}\n";
    let (p, rows) = parse_with(src, true, |ast, sm| {
        let line_of = |d: DeclId| sm.line_col(ast.decls.get(d).loc()).unwrap().line;
        let mut out = Vec::new();
        for (fd, _) in ast.decls.friend_forms() {
            let FriendFormAnswer::Row(v) = ast.friend_form(fd) else { continue };
            let at = v.name_loc();
            let ent = v.entity().expect("row must name a candidate entity");
            let first = ast.first(ent);
            let wr = ast
                .written_refs
                .iter()
                .find(|(_, e)| e.range.lo == at)
                .map(|(_, e)| *e)
                .expect("written_refs entry at friend name_loc");
            assert_eq!(wr.entity, Some(first));
            let parent = ast.decls.get(first).ctx().map(|c| name(ast, c)).unwrap_or_default();
            out.push((sm.line_col(at).unwrap().line, line_of(first), parent));
        }
        out
    });
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    let want = vec![
        // N1: I::f is constrained (line 2), N1::f is unconstrained (line 3) -> picks N1::f.
        (4, 3, "N1".to_owned()),
        // N2: I::f is unconstrained (line 7), N2::f is constrained (line 8) -> picks N2::f.
        (9, 8, "N2".to_owned()),
        // N3: both match `void(const T&)` (T shifted from depth 1 to 0) -> first-declared N3::I::peek.
        (14, 12, "N3::I".to_owned()),
        // N4: I::g has trailing requires (line 17), N4::g does not (line 18) -> picks N4::g.
        (19, 18, "N4".to_owned()),
    ];
    assert_eq!(rows, want);
}

#[test]
fn friend_bindings_report_namespace_lookup_choices() {
    use kiln_ast::friend_form::FriendBindingRule::{InnermostNamespace, Ordinary};

    let inputs = [
        (
            include_str!(
                "../../../tests/conformance/class.friend/binding-ordinary-template-id-run.cpp"
            ),
            Ordinary,
            "acme::inner::g",
            false,
        ),
        (
            include_str!(
                "../../../tests/conformance/class.friend/binding-innermost-template-run.cpp"
            ),
            InnermostNamespace,
            "legacy::h",
            true,
        ),
        (
            include_str!(
                "../../../tests/conformance/class.friend/binding-excludes-inline-namespace.cpp"
            ),
            InnermostNamespace,
            "N::f",
            true,
        ),
    ];
    for (src, rule, bound, introduces) in inputs {
        let (_, got) = parse_with(src, false, |ast, _| {
            let d = ast.decls.ids().find(|&d| ast.decls.get(d).kind() == DeclKind::Friend).unwrap();
            let binding = ast.friend_binding(d);
            let t = binding.bound.unwrap();
            assert_eq!(ast.first(t), t);
            let matched = if rule == Ordinary {
                let FriendTarget::Decl(specialization) = ast.decls.friend_target(d) else {
                    panic!("expected a resolved specialization")
                };
                assert_eq!(t, ast.first(specialization));
                ast.spec_info(t).expect("actual function specialization").1.template
            } else {
                t
            };
            (binding.rule, name(ast, matched), binding.introduces)
        });
        assert_eq!(got, (rule, bound.to_owned(), introduces));
    }
}

#[test]
fn friend_bindings_cover_types_qualified_members_and_substitution() {
    use kiln_ast::friend_form::FriendBindingRule::{
        EnclosingClass, InnermostNamespace, Ordinary, Qualified,
    };

    let src = r"
struct Existing;
namespace Q { struct Named; }
template<class T> struct Tag;
template<class T> void g(T);
struct C {
  friend struct Existing;
  friend struct Introduced;
  friend Existing;
  friend int;
  friend struct Tag<int>;
  friend struct Q::Named;
  friend void ::g<int>(int);
};
struct A { A(); ~A(); operator int() const; };
struct B {
  friend A::A();
  friend A::~A();
  friend A::operator int() const;
};
template<class T> struct Outer {
  template<class U> struct Nested;
  struct Inner { template<class U> friend struct Nested; };
};
void local() {
  void seen(int);
  struct L { friend void seen(int); friend struct Local; };
}
template<class T> struct Dep {
  friend T;
  friend void g<>(T);
};
template struct Dep<Existing>;
";
    let (parsed, rows) = parse_with(src, false, |ast, _| {
        ast.decls
            .ids()
            .filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend)
            .map(|d| {
                let b = ast.friend_binding(d);
                let target = b.bound.map(|t| {
                    assert_eq!(t, ast.first(t));
                    let mut result = name(ast, t);
                    if let Some((_, spec)) = ast.spec_info(t) {
                        kiln_ast::types::write_arg_list_scoped_of(
                            &ast.types,
                            &AstNames::new(ast),
                            t,
                            spec.print_args,
                            &mut result,
                        );
                    }
                    result
                });
                (b.rule, target, b.introduces)
            })
            .collect::<Vec<_>>()
    });
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    for (rule, target, introduces) in [
        (InnermostNamespace, "Existing", false),
        (InnermostNamespace, "Introduced", true),
        (Ordinary, "Existing", false),
        (Ordinary, "Tag<int>", false),
        (Qualified, "Q::Named", false),
        (Qualified, "g<int>", false),
        (Qualified, "A::A", false),
        (Qualified, "A::~A", false),
        (Qualified, "A::operator int", false),
        (EnclosingClass, "Outer::Nested", false),
        (InnermostNamespace, "seen", false),
        (InnermostNamespace, "Local", true),
        (Ordinary, "T", false),
        (Ordinary, "g", false),
        (Ordinary, "g<Existing>", false),
    ] {
        assert!(rows.contains(&(rule, Some(target.to_owned()), introduces)), "{target}: {rows:?}");
    }
    assert!(rows.contains(&(Ordinary, None, false)), "{rows:?}");
    assert_eq!(
        rows.iter().filter(|r| **r == (Ordinary, Some("Existing".to_owned()), false)).count(),
        2
    );
}

#[test]
fn friend_bindings_report_subtree_using_declarations_and_replay() {
    use kiln_ast::friend_form::FriendBindingRule::{
        InnermostNamespace, InnermostNamespaceSubtree, Ordinary,
    };

    let src = include_str!(
        "../../../tests/conformance/class.friend/binding-class-template-subtree-run.cpp"
    );
    let (parsed, rows) = parse_with(src, false, |ast, _| {
        let names = AstNames::for_debug_info(ast);
        let name = |d| {
            let mut out = String::new();
            names.write_decl_name(d, true, &mut out);
            out
        };
        ast.decls
            .ids()
            .filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend)
            .map(|d| {
                let b = ast.friend_binding(d);
                assert!(!b.introduces, "{b:?}");
                assert!(b.via.is_none_or(|u| ast.decls.get(u).kind() == DeclKind::Using));
                (b.rule, b.bound.map(name), b.via.map(name))
            })
            .collect::<Vec<_>>()
    });
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    for (rule, target, via, count) in [
        (InnermostNamespaceSubtree, Some("InlineCase::Nested::A"), None, 1),
        (InnermostNamespace, Some("UDeclCase::Nested::A"), Some("UDeclCase::A"), 3),
        (InnermostNamespaceSubtree, Some("UDirCase::Nested::A"), None, 1),
        (InnermostNamespace, None, None, 1),
        (InnermostNamespace, Some("Outside::A"), Some("Replay::A"), 1),
        (Ordinary, Some("Outside::Plain"), Some("TypeClient::Plain"), 1),
        (InnermostNamespace, Some("Outside::Tag"), Some("TypeClient::Tag"), 1),
    ] {
        let n =
            rows.iter().filter(|(r, t, u)| (*r, t.as_deref(), u.as_deref()) == (rule, target, via));
        assert_eq!(n.count(), count, "{target:?}: {rows:?}");
    }
    assert_eq!(rows.len(), 9, "{rows:?}");

    let src = include_str!(
        "../../../tests/conformance/class.friend/binding-class-template-excludes-outside.cpp"
    );
    parse_with(src, false, |ast, _| {
        let d = ast.decls.ids().find(|&d| ast.decls.get(d).kind() == DeclKind::Friend).unwrap();
        let b = ast.friend_binding(d);
        assert_eq!((b.rule, b.introduces, b.via), (InnermostNamespace, true, None));
        assert_eq!(name(ast, b.bound.unwrap()), "Client::A");
    });
}

#[test]
fn friend_bindings_keep_the_shadow_owner_for_function_template_ids() {
    let src = "\
namespace Source { template<class U> void f(U); }\n\
namespace Client {\n\
  using Source::f;\n\
  struct C { friend void f<>(C); };\n\
  template<class T> struct D { friend void f<>(T); };\n\
  template struct D<int>;\n\
}\n";
    let (parsed, count) = parse_with(src, false, |ast, _| {
        ast.decls
            .ids()
            .filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend)
            .inspect(|&d| {
                let b = ast.friend_binding(d);
                let u = b.via.expect("lookup's using-declaration");
                assert_eq!(ast.decls.get(u).kind(), DeclKind::Using);
                assert_eq!(name(ast, u), "Client::f");
                assert_eq!(b.rule, kiln_ast::FriendBindingRule::Ordinary);
                assert_eq!(name(ast, b.bound.unwrap()), "Source::f");
            })
            .count()
    });
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(count, 3);
}

#[test]
fn friend_bindings_select_the_shadow_owner_after_dependent_overload_selection() {
    let src = "\
namespace Left { template<class U> void choose(U); }\n\
namespace Right { template<class U> void choose(U*); }\n\
namespace Client {\n\
  using Left::choose;\n\
  using Right::choose;\n\
  template<class T> struct Mix { friend void choose<>(T*); };\n\
  template struct Mix<int>;\n\
}\n";
    let (parsed, rows) = parse_with(src, false, |ast, sources| {
        ast.decls
            .ids()
            .filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend)
            .map(|d| {
                let b = ast.friend_binding(d);
                let bound = b.bound.map(|t| name(ast, t));
                let via_line = b.via.map(|u| {
                    assert_eq!(ast.decls.get(u).kind(), DeclKind::Using);
                    sources.line_col(ast.decls.get(u).loc()).unwrap().line
                });
                (bound, via_line)
            })
            .collect::<Vec<_>>()
    });
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(rows, vec![(None, None), (Some("Right::choose".to_owned()), Some(5))]);
}

#[test]
fn friend_bindings_report_using_declarations_for_qualified_types() {
    use kiln_ast::FriendBindingRule::{Ordinary, Qualified};

    let src = "\
namespace Source { struct Plain; struct Tag; template<class T> struct Pack; }\n\
namespace Qual { using Source::Plain; using Source::Tag; using Source::Pack; }\n\
using Source::Pack;\n\
struct Owner {\n\
  friend Qual::Plain;\n\
  friend struct Qual::Tag;\n\
  friend Qual::Pack<int>;\n\
  friend Pack<int>;\n\
  friend struct Qual::Pack<char>;\n\
  friend struct Pack<long>;\n\
};\n";
    let (parsed, rows) = parse_with(src, false, |ast, _| {
        ast.decls
            .ids()
            .filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend)
            .map(|d| {
                let b = ast.friend_binding(d);
                let u = b.via.expect("friend selected through a using-declaration");
                assert_eq!(ast.decls.get(u).kind(), DeclKind::Using);
                assert!(!b.introduces);
                (b.rule, name(ast, b.bound.unwrap()), name(ast, u))
            })
            .collect::<Vec<_>>()
    });
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    let want = [
        (Qualified, "Source::Plain", "Qual::Plain"),
        (Qualified, "Source::Tag", "Qual::Tag"),
        (Qualified, "Source::Pack", "Qual::Pack"),
        (Ordinary, "Source::Pack", "Pack"),
        (Qualified, "Source::Pack", "Qual::Pack"),
        (Ordinary, "Source::Pack", "Pack"),
    ];
    assert_eq!(rows, want.map(|(rule, target, via)| (rule, target.to_owned(), via.to_owned())));
}

#[test]
fn elaborated_friend_template_ids_keep_the_using_declaration_after_substitution() {
    let src = "\
namespace Source { template<class T> struct Pack; }\n\
using Source::Pack;\n\
template<class T> struct Owner { friend struct Pack<T>; };\n\
template struct Owner<int>;\n";
    let (parsed, rows) = parse_with(src, false, |ast, _| {
        ast.decls
            .ids()
            .filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend)
            .map(|d| {
                let b = ast.friend_binding(d);
                let u = b.via.expect("friend selected through a using-declaration");
                assert_eq!(ast.decls.get(u).kind(), DeclKind::Using);
                assert_eq!(b.rule, kiln_ast::FriendBindingRule::Ordinary);
                name(ast, u)
            })
            .collect::<Vec<_>>()
    });
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(rows, ["Pack", "Pack"]);
}

#[test]
fn friend_bindings_report_class_key_namespace_nominations() {
    use kiln_ast::FriendBindingRule::{InnermostNamespace, InnermostNamespaceSubtree};

    let direct = include_str!("../../../tests/conformance/class.friend/class-key-nominee-run.cpp");
    let controls =
        include_str!("../../../tests/conformance/class.friend/class-key-nominee-scope-run.cpp");
    let direct_expected = [(InnermostNamespaceSubtree, "legacy::impl::X", None, false)];
    let controls_expected = [
        (InnermostNamespaceSubtree, "Inline::In::X", None, false),
        (InnermostNamespaceSubtree, "Chain::In::Deep::X", None, false),
        (InnermostNamespace, "Outside::X", Some("Decl::X"), false),
        (InnermostNamespaceSubtree, "Outside::X", Some("DescendantDecl::In::X"), false),
        (InnermostNamespace, "IgnoreOutside::X", None, true),
        (InnermostNamespace, "IgnoreLate::X", None, true),
        (InnermostNamespace, "Outside::IgnoreOuter::X", None, true),
        (InnermostNamespace, "ExactWins::In::X", Some("ExactWins::X"), false),
    ];
    let outer = include_str!(
        "../../../tests/conformance/class.friend/class-key-nominee-outer-directive-run.cpp"
    );
    let outer_expected = [
        (InnermostNamespace, "outer::legacy::X", None, true),
        (InnermostNamespace, "Global::X", None, true),
        (InnermostNamespace, "X", None, true),
    ];
    let outer_template = include_str!(
        "../../../tests/conformance/temp.friend/class-template-nominee-outer-directive-run.cpp"
    );
    let outer_template_expected = [(InnermostNamespace, "outer::legacy::X", None, true)];
    let exact_template = include_str!(
        "../../../tests/conformance/temp.friend/class-template-friend-using-declaration-run.cpp"
    );
    let exact_template_expected =
        [(InnermostNamespace, "legacy::impl::X", Some("legacy::X"), false); 4];
    let local = include_str!(
        "../../../tests/conformance/class.friend/local-class-friend-using-declaration-run.cpp"
    );
    let local_expected = [(InnermostNamespace, "legacy::impl::X", Some("X"), false)];
    for (src, expected) in [
        (direct, &direct_expected[..]),
        (controls, &controls_expected[..]),
        (outer, &outer_expected[..]),
        (outer_template, &outer_template_expected[..]),
        (exact_template, &exact_template_expected[..]),
        (local, &local_expected[..]),
    ] {
        let (parsed, rows) = parse_with(src, false, |ast, _| {
            let names = AstNames::for_debug_info(ast);
            let write_name = |d| {
                let mut out = String::new();
                names.write_decl_name(d, true, &mut out);
                out
            };
            ast.decls
                .ids()
                .filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend)
                .map(|d| {
                    let b = ast.friend_binding(d);
                    let t = b.bound.expect("a selected or introduced tag");
                    assert_eq!(t, ast.first(t));
                    assert!(b.via.is_none_or(|u| ast.decls.get(u).kind() == DeclKind::Using));
                    (b.rule, write_name(t), b.via.map(write_name), b.introduces)
                })
                .collect::<Vec<_>>()
        });
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        let observed = rows.iter().map(|(r, t, v, i)| (*r, t.as_str(), v.as_deref(), *i));
        assert!(observed.eq(expected.iter().copied()), "{rows:?}");
    }
}

#[test]
fn unqualified_friend_template_pattern_binds_the_matching_namespace_template() {
    let src = r"
namespace n {
  template<class U> int g(U*);
  template<class U> int g(U);
  template<class U> int h(U, int);
  template<class T> struct S {
    template<class V> friend int g(V);
    template<class V> friend int h(V, T);
  };
  template struct S<int>;
}
";
    let (parsed, rows) = parse_with(src, false, |ast, sources| {
        ast.decls
            .ids()
            .filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend)
            .map(|d| {
                let b = ast.friend_binding(d);
                assert_eq!(b.rule, kiln_ast::FriendBindingRule::InnermostNamespace);
                assert!(!b.introduces);
                b.bound.map(|target| {
                    assert_eq!(target, ast.first(target));
                    assert_eq!(ast.decls.get(target).kind(), DeclKind::FunctionTemplate);
                    sources.line_col(ast.decls.get(target).loc()).unwrap().line
                })
            })
            .collect::<Vec<_>>()
    });
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(rows, [Some(4), None, Some(4), Some(5)]);
}

#[test]
fn deferred_friend_bindings_report_the_pattern_and_instantiation_separately() {
    use kiln_ast::FriendBindingStatus::{Bound, DeferredToInstantiation, Unresolved};

    let src = concat!(
        include_str!("../../../tests/conformance/temp.friend/deferred-binding-patterns.cpp"),
        "\ntemplate struct sample::Entry<int>;\n",
        "template struct sample::Pool<int>;\n",
    );
    let (parsed, (deferred, bound, unresolved)) = parse_with(src, false, |ast, _| {
        let (mut deferred, mut bound, mut unresolved) = (Vec::new(), Vec::new(), 0);
        for fd in ast.decls.ids().filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend) {
            let binding = ast.friend_binding(fd);
            match binding.status() {
                DeferredToInstantiation => {
                    assert_eq!(binding.rule, kiln_ast::FriendBindingRule::InnermostNamespace);
                    assert_eq!(
                        (binding.bound, binding.via, binding.introduces),
                        (None, None, false)
                    );
                    assert!(ast.instantiated_from(fd).is_none());
                    let FriendTarget::Decl(target) = ast.decls.friend_target(fd) else {
                        panic!("deferred friend without a declaration pattern");
                    };
                    if ast.decls.get(target).kind() == DeclKind::FunctionTemplate {
                        assert!(ast.friend_form(fd).row().unwrap().has(FriendFormFlags::DEPENDENT));
                    } else {
                        assert!(matches!(ast.friend_form(fd), FriendFormAnswer::None));
                    }
                    deferred.push(name(ast, target));
                }
                Bound => bound.push(name(ast, binding.bound.unwrap())),
                Unresolved => {
                    assert_eq!(binding.rule, kiln_ast::FriendBindingRule::Ordinary);
                    assert!(matches!(ast.decls.friend_target(fd), FriendTarget::Type { .. }));
                    unresolved += 1;
                }
            }
        }
        (deferred, bound, unresolved)
    });
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(
        deferred,
        ["sample::EntryScope", "sample::use_entry", "sample::check_entry", "sample::PoolItem"]
    );
    assert_eq!(
        bound,
        [
            "sample::Entry",
            "sample::EntryScope",
            "sample::Entry",
            "sample::use_entry",
            "sample::check_entry",
            "sample::PoolItem"
        ]
    );
    assert_eq!(unresolved, 1);
}

#[test]
fn dependent_function_friends_report_definition_lookup_sets() {
    let src = "namespace acme {\n\
  int h(long);\n\
  int h(double);\n\
  int h(long);\n\
  template<class U> int g(U, long);\n\
  template<class U> int g(U, double);\n\
  int g(int, int);\n\
}\n\
namespace other { int h(long); int h(double); }\n\
template<class T> struct S { friend int ::acme::h(T); };\n\
template<class T> struct G { template<class U> friend int ::acme::g(U, T); };\n\
namespace local {\n\
  int h(long);\n\
  int h(double);\n\
  inline namespace v1 { int h(int); }\n\
  using namespace other;\n\
  template<class T> struct U { friend int h(T); };\n\
}\n";
    let (parsed, lines) = parse_with(src, false, |ast, sm| {
        let line_of = |d: DeclId| sm.line_col(ast.decls.get(d).loc()).unwrap().line;
        let mut lines = Vec::new();
        for fd in ast.decls.ids().filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend) {
            let FriendFormAnswer::Row(row) = ast.friend_form(fd) else {
                panic!("expected a dependent function row on line {}", line_of(fd));
            };
            assert_eq!(row.kind(), FriendFormKind::Function);
            assert!(row.has(FriendFormFlags::DEPENDENT));
            assert!(row.found_complete());
            assert_eq!(row.entity(), None);
            assert_eq!(ast.friend_binding(fd).bound, None);
            let found = row
                .found()
                .map(|d| {
                    assert_eq!(d, ast.first(d), "the set stores first declarations");
                    line_of(d)
                })
                .collect::<Vec<_>>();
            lines.push((line_of(fd), found));
        }
        lines
    });
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(lines, [(10, vec![2, 3]), (11, vec![5, 6, 7]), (17, vec![13, 14])]);
}

#[test]
fn dependent_local_friend_uses_only_the_innermost_block() {
    let src = "void g(double);
template<class T> void outer() {
  void g(T);
  void g(long);
  struct Inner { friend void g(T); };
}
";
    let (parsed, ()) = parse_with(src, false, |ast, sm| {
        let fd = ast.decls.ids().find(|&d| ast.decls.get(d).kind() == DeclKind::Friend).unwrap();
        let FriendFormAnswer::Row(row) = ast.friend_form(fd) else {
            panic!("expected a dependent function row");
        };
        assert!(row.has(FriendFormFlags::DEPENDENT));
        assert!(row.found_complete());
        let line_of = |d: DeclId| sm.line_col(ast.decls.get(d).loc()).unwrap().line;
        assert_eq!(row.found().map(line_of).collect::<Vec<_>>(), [3, 4]);
        assert_eq!(ast.friend_binding(fd).bound.map(line_of), Some(3));
    });
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
}

#[test]
fn dependent_function_friend_lookup_stays_at_definition_when_binding_changes() {
    let src = "namespace acme { inline namespace v1 { int h(int); } }\n\
template<class T> struct S { friend int ::acme::h(T); };\n\
namespace acme { int h(long); }\n\
template struct S<long>;\n";
    let (parsed, ()) = parse_with(src, false, |ast, sm| {
        let line_of = |d: DeclId| sm.line_col(ast.decls.get(d).loc()).unwrap().line;
        let friends = ast
            .decls
            .ids()
            .filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend)
            .collect::<Vec<_>>();
        let [pattern, resolved] = friends[..] else { panic!("expected two friends: {friends:?}") };
        let FriendFormAnswer::Row(row) = ast.friend_form(pattern) else {
            panic!("expected a dependent function row");
        };
        assert_eq!(row.kind(), FriendFormKind::Function);
        assert!(row.has(FriendFormFlags::DEPENDENT));
        assert!(row.found_complete());
        let candidate = row.entity().expect("the definition-time candidate");
        assert_eq!(line_of(candidate), 1);
        assert_eq!(row.found().collect::<Vec<_>>(), [candidate]);
        assert_eq!(ast.friend_binding(pattern).bound, Some(candidate));
        let bound = ast.friend_binding(resolved).bound.expect("the resolved function");
        assert_eq!(line_of(bound), 3);
        assert_ne!(bound, candidate);
    });
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
}

#[test]
fn dependent_friend_lookup_distinguishes_complete_empty_and_unavailable() {
    let src = "template<class> struct Fwd;
template<class> struct Ready {};
template<class T> struct S {
  friend void T::unknown();
  friend void Fwd<T>::forward();
  friend void Ready<T>::missing();
  friend void introduced(T);
};
namespace Other { int h(long); int h(double); }
namespace Via { using Other::h; template<class T> struct G { friend int h(T); }; }
";
    let (parsed, rows) = parse_with(src, false, |ast, sm| {
        let line_of = |d: DeclId| sm.line_col(ast.decls.get(d).loc()).unwrap().line;
        ast.decls
            .friend_forms()
            .map(|(fd, _)| {
                let FriendFormAnswer::Row(row) = ast.friend_form(fd) else {
                    panic!("expected a dependent function row");
                };
                assert_eq!(row.kind(), FriendFormKind::Function);
                assert!(row.has(FriendFormFlags::DEPENDENT));
                if line_of(fd) == 10 {
                    assert_eq!(row.entity(), None, "using-declaration targets are lookup evidence");
                    assert_eq!(ast.friend_binding(fd).bound, None);
                }
                (line_of(fd), row.found_complete(), row.found().map(line_of).collect::<Vec<_>>())
            })
            .collect::<Vec<_>>()
    });
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(
        rows,
        [
            (4, false, vec![]),
            (5, false, vec![]),
            (6, true, vec![]),
            (7, true, vec![]),
            (10, true, vec![9, 9])
        ]
    );
}

#[test]
fn friend_binding_introduces_tracks_the_entity_created_at_each_stage() {
    let src = "
template<class T> struct S {
  friend struct Hidden;
  friend int hidden(S);
  template<class U> friend int tmpl(U);
};
template struct S<int>;
";
    let (parsed, rows) = parse_with(src, false, |ast, _| {
        let rows = ast
            .decls
            .ids()
            .filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend)
            .map(|d| ast.friend_binding(d))
            .collect::<Vec<_>>();
        assert_eq!(rows[0].bound, rows[3].bound);
        assert!(rows[0].bound.is_some());
        rows.into_iter().map(|b| (b.bound.is_some(), b.introduces)).collect::<Vec<_>>()
    });
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(
        rows,
        [(true, true), (false, false), (false, false), (true, false), (true, true), (true, true)]
    );
}

#[test]
fn defaulted_comparison_records_the_generated_friend_equality() {
    let src = "
namespace std {
  struct strong_ordering {
    signed char value;
    static const strong_ordering less, equal, equivalent, greater;
  };
  inline constexpr strong_ordering strong_ordering::less{-1};
  inline constexpr strong_ordering strong_ordering::equal{0};
  inline constexpr strong_ordering strong_ordering::equivalent{0};
  inline constexpr strong_ordering strong_ordering::greater{1};
}
struct X { friend auto operator<=>(const X&, const X&) = default; };
";
    let (parsed, rows) = parse_with(src, false, |ast, _| {
        ast.decls
            .ids()
            .filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend)
            .map(|d| ast.friend_binding(d))
            .filter(|b| b.rule == kiln_ast::FriendBindingRule::Implicit)
            .map(|b| {
                let f = b.bound.expect("generated equality friend");
                assert_eq!(f, ast.first(f));
                assert!(!b.introduces);
                assert!(b.via.is_none());
                name(ast, f)
            })
            .collect::<Vec<_>>()
    });
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(rows, ["operator=="]);
}
