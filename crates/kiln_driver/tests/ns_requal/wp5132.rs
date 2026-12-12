//! WP-5132: a dependent call whose callee is qualified in a non-dependent
//! namespace (`sys::swapByteOrder(v)` with a dependent `v`). A qualified
//! name suppresses argument-dependent lookup (`[basic.lookup.argdep]/1`)
//! and is not a dependent name (`[temp.dep.general]/2`), so the set its
//! qualified lookup finds at the template definition is final
//! (`[temp.dep.candidate]` applies to unqualified names only). Respelling
//! its qualifier certifies when the proposed qualifier finds exactly that
//! set at the definition, and keeps refusing when the call is held by a
//! type that can be mangled and the spelling changes.

use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_driver::front_end::FrontEnd;
use kiln_driver::{
    RequalReason, RequalSession, requal_admissible, respell_admissible,
    respell_admissible_projected,
};

use super::{Scratch, ns, parse, parse_at_compat, row, spell};

/// Reduced from real code (public LLVM): a byte-order helper called
/// through `sys::` under `using namespace llvm;`.
const REPRO: &str = "namespace llvm { namespace sys { template<class T> void swapByteOrder(T&); } }
using namespace llvm;
template<class T> T getU(T v) { sys::swapByteOrder(v); return v; }
";

fn plain<'a>(fe: &'a FrontEnd<'_, '_>) -> RequalSession<'a, 'static> {
    RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE)
}

/// The `Expr` row of the callee named `name` in the `n`th occurrence of
/// `call` (a call text that starts with its qualifier).
fn callee(fe: &FrontEnd<'_, '_>, src: &str, call: &str, name: &str, n: usize) -> WrittenRefId {
    let at = src.match_indices(call).nth(n).unwrap_or_else(|| panic!("no {call} #{n}")).0;
    row(fe, at + call.find(name).unwrap(), RefRole::Expr)
}

fn spelled(
    fe: &FrontEnd<'_, '_>,
    result: Result<Vec<kiln_source::symbol::Symbol>, RequalReason>,
    rooted: bool,
) -> Result<String, RequalReason> {
    result.map(|path| spell(fe.ast, &path, rooted))
}

#[test]
fn repro_certifies_the_llvm_sys_respelling() {
    let verdicts = parse(REPRO, |fe, _, _| {
        let ast = fe.ast;
        let session = plain(fe);
        let call = callee(fe, REPRO, "sys::swapByteOrder(v)", "swapByteOrder", 0);
        let nns = row(fe, REPRO.find("sys::swapByteOrder(v)").unwrap(), RefRole::Nns);
        let tu = NsRef::Real(ast.tu);
        let sys = NsRef::Real(ns(ast, &["llvm", "sys"]));
        assert_eq!(respell_admissible(&session, call, 0, tu, false), Ok(vec![]));
        assert_eq!(respell_admissible(&session, nns, 0, tu, false), Ok(vec![]));
        // Unqualified, the callee would become a dependent name with
        // argument-dependent lookup at instantiation.
        assert_eq!(
            respell_admissible(&session, call, 1, tu, false),
            Err(RequalReason::DependentName)
        );
        [false, true]
            .map(|rooted| spelled(fe, respell_admissible(&session, call, 1, sys, rooted), rooted))
    });
    assert_eq!(verdicts, [Ok("llvm::sys::".to_owned()), Ok("::llvm::sys::".to_owned())]);
    for spelling in verdicts.iter().flatten() {
        let edited = REPRO.replace("{ sys::", &format!("{{ {spelling}"));
        parse(&format!("{edited}template int getU<int>(int);\n"), |_, _, _| {});
    }
}

/// The namespace-move image, with the resolved call `sys::one(v)` as its
/// twin: `llvm::sys` renamed in place to `llvm::host`, and the members of
/// `llvm::sys` moved into `llvm::support` (placed in its opening, before
/// the template). The dependent call certifies exactly where its resolved
/// twin does.
#[test]
fn namespace_move_image_certifies() {
    let src = "namespace llvm { namespace support { } }
namespace llvm { namespace sys { template<class T> void swapByteOrder(T&); void one(int&); } }
using namespace llvm;
template<class T> T getU(T v) { sys::swapByteOrder(v); return v; }
int getO(int v) { sys::one(v); return v; }
";
    let (renamed, moved) = parse(src, |fe, _, _| {
        let ast = fe.ast;
        let pp = fe.pp.record().unwrap();
        let tu = NsRef::Real(ast.tu);
        let sys_decl = ns(ast, &["llvm", "sys"]);
        let (sys, support) = (NsRef::Real(sys_decl), NsRef::Real(ns(ast, &["llvm", "support"])));
        let call = callee(fe, src, "sys::swapByteOrder(v)", "swapByteOrder", 0);
        let twin = callee(fe, src, "sys::one(v)", "one", 0);
        let verdicts = |session: &RequalSession<'_, '_>, target| {
            let both = |id| {
                assert!(respell_admissible(session, id, 0, tu, false).is_err());
                let path = spelled(fe, respell_admissible(session, id, 1, target, true), true);
                let projected =
                    spelled(fe, respell_admissible_projected(session, id, 1, true), true);
                assert_eq!(path, projected);
                path
            };
            let (dependent, resolved) = (both(call), both(twin));
            assert_eq!(dependent, resolved);
            dependent
        };
        let host = [ast.symbols().intern("llvm"), ast.symbols().intern("host")];
        let cf = NsCounterfactual { rename_ns: &[(sys_decl, &host)], ..NsCounterfactual::NONE };
        let renamed = verdicts(&RequalSession::new(ast, fe.sm, pp, &cf), sys);
        let member =
            |kind| ast.members(sys_decl).find(|&d| ast.decls.get(d).kind() == kind).unwrap();
        let members = [member(DeclKind::FunctionTemplate), member(DeclKind::Function)];
        let add = members.map(|d| (support, d));
        let remove = members.map(|d| (sys, d));
        let cf = NsCounterfactual { add: &add, remove: &remove, ..NsCounterfactual::NONE };
        let off = u32::try_from(src.find("support { ").unwrap() + "support { ".len()).unwrap();
        let at = fe.sm.loc(fe.main_file.unwrap(), off);
        let places = members.map(|d| (d, at));
        let session = RequalSession::with_placements(ast, fe.sm, pp, &cf, &places).unwrap();
        assert_eq!(
            respell_admissible(&session, call, 1, sys, true),
            Err(RequalReason::QualifierUnstable)
        );
        (renamed, verdicts(&session, support))
    });
    assert_eq!(renamed.as_deref(), Ok("::llvm::host::"));
    assert_eq!(moved.as_deref(), Ok("::llvm::support::"));
    let tail = "template int getU<int>(int);\nint main() { return getO(1) == 1 ? 0 : 1; }\n";
    let renamed_src =
        src.replace("namespace sys", "namespace host").replace(" sys::", " ::llvm::host::");
    parse(&format!("{renamed_src}{tail}"), |_, _, _| {});
    let moved_src = src
        .replace(
            "namespace support { }",
            "namespace support { template<class T> void swapByteOrder(T&); void one(int&); }",
        )
        .replace(
            "namespace sys { template<class T> void swapByteOrder(T&); void one(int&); }",
            "namespace sys { }",
        )
        .replace(" sys::", " ::llvm::support::");
    parse(&format!("{moved_src}{tail}"), |_, _, _| {});
}

/// The proposed qualifier would find an extra overload: refused.
#[test]
fn an_extra_overload_found_by_the_new_qualifier_refuses() {
    let src = "namespace llvm { namespace sys {
  inline namespace v1 { template<class T> void swapByteOrder(T&); }
  void swapByteOrder(long&);
} }
using namespace llvm;
template<class T> T getU(T v) { sys::v1::swapByteOrder(v); return v; }
";
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session = plain(fe);
        let call = callee(fe, src, "sys::v1::swapByteOrder(v)", "swapByteOrder", 0);
        assert_eq!(respell_admissible(&session, call, 0, NsRef::Real(ast.tu), false), Ok(vec![]));
        let v1 = NsRef::Real(ns(ast, &["llvm", "sys", "v1"]));
        assert_eq!(
            spelled(fe, respell_admissible(&session, call, 2, v1, true), true).as_deref(),
            Ok("::llvm::sys::v1::")
        );
        // `llvm::sys::` also finds `sys::swapByteOrder(long&)`.
        let sys = NsRef::Real(ns(ast, &["llvm", "sys"]));
        assert_eq!(
            respell_admissible(&session, call, 2, sys, true),
            Err(RequalReason::QualifierUnstable)
        );
        // Replacing `sys` alone keeps `v1::`, the same set.
        assert_eq!(
            spelled(fe, respell_admissible(&session, call, 1, sys, true), true).as_deref(),
            Ok("::llvm::sys::")
        );
    });
}

/// Through an inline namespace: certified while the inline view finds the
/// same set, refused when it misses an overload of the enclosing namespace.
#[test]
fn inline_namespace_view_certifies_when_the_set_is_the_same() {
    let src = "namespace llvm { namespace sys {
  inline namespace v1 { template<class T> void swapByteOrder(T&); }
} }
namespace llvm { namespace io {
  inline namespace v1 { template<class T> void swapByteOrder(T&); }
  void swapByteOrder(long&);
} }
using namespace llvm;
template<class T> T getU(T v) { sys::swapByteOrder(v); sys::v1::swapByteOrder(v); return v; }
template<class T> T getI(T v) { io::swapByteOrder(v); return v; }
";
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session = plain(fe);
        let via_inline = callee(fe, src, "sys::swapByteOrder(v)", "swapByteOrder", 0);
        let direct = callee(fe, src, "sys::v1::swapByteOrder(v)", "swapByteOrder", 0);
        let sys = NsRef::Real(ns(ast, &["llvm", "sys"]));
        let sys_v1 = NsRef::Real(ns(ast, &["llvm", "sys", "v1"]));
        let ok = |r| spelled(fe, r, true);
        assert_eq!(
            ok(respell_admissible(&session, via_inline, 1, sys_v1, true)).as_deref(),
            Ok("::llvm::sys::v1::")
        );
        assert_eq!(
            ok(respell_admissible(&session, direct, 2, sys, true)).as_deref(),
            Ok("::llvm::sys::")
        );
        // `io::` finds the template and `io::swapByteOrder(long&)`;
        // `io::v1::` misses the second.
        let io_call = callee(fe, src, "io::swapByteOrder(v)", "swapByteOrder", 0);
        let io_v1 = NsRef::Real(ns(ast, &["llvm", "io", "v1"]));
        assert_eq!(
            respell_admissible(&session, io_call, 1, io_v1, true),
            Err(RequalReason::QualifierUnstable)
        );
        let io = NsRef::Real(ns(ast, &["llvm", "io"]));
        assert_eq!(
            ok(respell_admissible(&session, io_call, 1, io, true)).as_deref(),
            Ok("::llvm::io::")
        );
    });
}

/// Through a using-declaration: certified when the proposed qualifier finds
/// the same using-shadow; naming the target directly, or a namespace whose
/// using-declaration sits beside another overload, is a different set.
#[test]
fn using_declaration_certifies_when_the_set_is_the_same() {
    let src = "namespace impl { template<class T> void swapByteOrder(T&); }
namespace llvm { namespace sys { using impl::swapByteOrder; } }
namespace wide { using impl::swapByteOrder; void swapByteOrder(long&); }
using namespace llvm;
template<class T> T getU(T v) { sys::swapByteOrder(v); return v; }
";
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session = plain(fe);
        let call = callee(fe, src, "sys::swapByteOrder(v)", "swapByteOrder", 0);
        let sys = NsRef::Real(ns(ast, &["llvm", "sys"]));
        assert_eq!(
            spelled(fe, respell_admissible(&session, call, 1, sys, false), false).as_deref(),
            Ok("llvm::sys::")
        );
        for target in [&["impl"][..], &["wide"]] {
            let target = NsRef::Real(ns(ast, target));
            assert_eq!(
                respell_admissible(&session, call, 1, target, true),
                Err(RequalReason::QualifierUnstable)
            );
        }
    });
}

/// A dependent qualifier (`T::f`, `B<T>::f`): no lookup at the definition,
/// still refused.
#[test]
fn a_dependent_qualifier_is_still_refused() {
    let src = "template<class T> struct B { static void f(T&); };
template<class T> T getU(T v) { T::f(v); B<T>::f(v); return v; }
";
    parse(src, |fe, _, _| {
        let session = plain(fe);
        let tu = NsRef::Real(fe.ast.tu);
        for call in ["T::f(v)", "B<T>::f(v)"] {
            let id = callee(fe, src, call, "f(v)", 0);
            assert_eq!(
                respell_admissible(&session, id, 0, tu, false),
                Err(RequalReason::DependentName)
            );
            assert_eq!(
                respell_admissible(&session, id, 0, tu, true),
                Err(RequalReason::DependentName)
            );
        }
    });
}

/// A dependent call in a function template's signature, or in another
/// type that can be mangled: the spelling is part of the symbol, so a
/// changed spelling refuses and the same spelling certifies (WP-4445).
#[test]
fn a_held_dependent_call_keeps_its_spelling() {
    let src = "namespace llvm { namespace sys { template<class T> int swapByteOrder(T&); } }
using namespace llvm;
template<class T> auto ret(T v) -> decltype(sys::swapByteOrder(v));
template<class T> decltype(sys::swapByteOrder(*(T*)0)) lead(T v);
template<class T> void parm(T v, decltype(llvm::sys::swapByteOrder(v)));
template<class T> void body(T v) { using U = decltype(sys::swapByteOrder(v)); U u = 0; (void)u; }
template<class T> void plain(T v) { sys::swapByteOrder(v); }
";
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session = plain(fe);
        let tu = NsRef::Real(ast.tu);
        let sys = NsRef::Real(ns(ast, &["llvm", "sys"]));
        let held: Vec<_> =
            (0..4).map(|n| callee(fe, src, "sys::swapByteOrder(", "swapByteOrder", n)).collect();
        for &id in &held {
            assert_eq!(fe.ast.written_refs.get(id).held_by_mangled_type(), Some(true));
            assert_eq!(respell_admissible(&session, id, 0, tu, false), Ok(vec![]));
            assert_eq!(
                respell_admissible(&session, id, 0, tu, true),
                Err(RequalReason::DependentName)
            );
        }
        // Written `llvm::sys::`: the same path keeps the spelling.
        let parm = held[2];
        assert_eq!(
            spelled(fe, respell_admissible(&session, parm, 2, sys, false), false).as_deref(),
            Ok("llvm::sys::")
        );
        assert_eq!(
            respell_admissible(&session, parm, 2, sys, true),
            Err(RequalReason::DependentName)
        );
        for &id in &held[..2] {
            assert_eq!(
                respell_admissible(&session, id, 1, sys, false),
                Err(RequalReason::DependentName)
            );
        }
        assert_eq!(
            respell_admissible(&session, held[3], 1, sys, true),
            Err(RequalReason::DependentName)
        );
        let body = callee(fe, src, "{ sys::swapByteOrder(v); }", "swapByteOrder", 0);
        assert_eq!(fe.ast.written_refs.get(body).held_by_mangled_type(), Some(false));
        assert_eq!(
            spelled(fe, respell_admissible(&session, body, 1, sys, true), true).as_deref(),
            Ok("::llvm::sys::")
        );
    });
}

/// Argument-dependent lookup stays on for an unqualified call and for an
/// operator, and is not this rule's for a parenthesized name; a qualified
/// operator-function-id is a qualified name.
#[test]
fn only_qualified_names_are_admitted() {
    let src = "namespace llvm { namespace sys {
  template<class T> void swapByteOrder(T&);
  struct W { };
  template<class T> W operator+(W, T);
} }
using namespace llvm;
using namespace llvm::sys;
template<class T> T getU(T v, W w) {
  swapByteOrder(v); (swapByteOrder)(v);
  w + v; operator+(w, v); sys::operator+(w, v);
  return v;
}
";
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session = plain(fe);
        let tu = NsRef::Real(ast.tu);
        let sys = NsRef::Real(ns(ast, &["llvm", "sys"]));
        let unqualified = callee(fe, src, "swapByteOrder(v); (", "swapByteOrder", 0);
        let parenthesized = callee(fe, src, "(swapByteOrder)(v)", "swapByteOrder", 0);
        for id in [unqualified, parenthesized] {
            assert_eq!(
                respell_admissible(&session, id, 0, tu, false),
                Err(RequalReason::DependentName)
            );
            assert_eq!(
                requal_admissible(&session, id, sys, true),
                Err(RequalReason::DependentName)
            );
        }
        let unqualified_op = callee(fe, src, "operator+(w, v); sys", "operator+", 0);
        assert_eq!(
            respell_admissible(&session, unqualified_op, 0, tu, false),
            Err(RequalReason::DependentName)
        );
        assert_eq!(
            requal_admissible(&session, unqualified_op, sys, true),
            Err(RequalReason::DependentName)
        );
        let at = src.find("w + v").unwrap() + 2;
        let operator = row(fe, at, RefRole::Operator);
        assert!(respell_admissible(&session, operator, 0, tu, false).is_err());
        assert!(requal_admissible(&session, operator, sys, true).is_err());
        let qualified_op = callee(fe, src, "sys::operator+(w, v)", "operator+", 0);
        assert_eq!(respell_admissible(&session, qualified_op, 0, tu, false), Ok(vec![]));
        assert_eq!(
            spelled(fe, respell_admissible(&session, qualified_op, 1, sys, true), true).as_deref(),
            Ok("::llvm::sys::")
        );
    });
}

/// Declarations after the template definition: a qualified name with a
/// non-dependent qualifier is looked up at the definition only
/// ([temp.res.general]/1, [temp.nondep]), so a later overload or
/// using-declaration is in neither the written nor the proposed set and
/// the respelling certifies. A declaration the projection places before
/// the definition is an extra overload and refuses, and one whose place
/// is not given has unknown visibility and refuses.
#[test]
fn declarations_after_the_definition_are_in_neither_set() {
    let src = "namespace other { void swapByteOrder(long&); void swapByteOrder(short&); }
namespace llvm { namespace sys { template<class T> void swapByteOrder(T&); /*EARLY*/ } }
using namespace llvm;
template<class T> T getU(T v) { sys::swapByteOrder(v); return v; }
namespace llvm { namespace sys { void swapByteOrder(int&); using other::swapByteOrder; /*LATE*/ } }
";
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let pp = fe.pp.record().unwrap();
        let call = callee(fe, src, "sys::swapByteOrder(v)", "swapByteOrder", 0);
        let tu = NsRef::Real(ast.tu);
        let sys_decl = ns(ast, &["llvm", "sys"]);
        let sys = NsRef::Real(sys_decl);
        let session = plain(fe);
        assert_eq!(
            spelled(fe, respell_admissible(&session, call, 1, sys, true), true).as_deref(),
            Ok("::llvm::sys::")
        );
        // Move `other::swapByteOrder(long&)` into `llvm::sys`.
        let other = ns(ast, &["other"]);
        let moved: DeclId =
            ast.members(other).find(|&d| ast.decls.get(d).kind() == DeclKind::Function).unwrap();
        let add = [(sys, moved)];
        let remove = [(NsRef::Real(other), moved)];
        let cf = NsCounterfactual { add: &add, remove: &remove, ..NsCounterfactual::NONE };
        let at = |marker: &str| {
            let off = u32::try_from(src.find(marker).unwrap()).unwrap();
            fe.sm.loc(fe.main_file.unwrap(), off)
        };
        let late = [(moved, at("/*LATE*/"))];
        let session = RequalSession::with_placements(ast, fe.sm, pp, &cf, &late).unwrap();
        assert_eq!(respell_admissible(&session, call, 0, tu, false), Ok(vec![]));
        assert_eq!(
            spelled(fe, respell_admissible(&session, call, 1, sys, true), true).as_deref(),
            Ok("::llvm::sys::")
        );
        let early = [(moved, at("/*EARLY*/"))];
        let session = RequalSession::with_placements(ast, fe.sm, pp, &cf, &early).unwrap();
        assert!(respell_admissible(&session, call, 0, tu, false).is_err());
        assert!(respell_admissible(&session, call, 1, sys, true).is_err());
        let session = RequalSession::new(ast, fe.sm, pp, &cf);
        assert!(respell_admissible(&session, call, 1, sys, true).is_err());
    });
}

/// A parenthesized qualified callee `(sys::f)(v)`: the postfix-expression
/// is not an unqualified-id, so argument-dependent lookup does not apply
/// ([basic.lookup.argdep]/1) and the callee is admitted like `sys::f(v)`.
/// Its held twin in a trailing return type keeps its spelling.
#[test]
fn a_parenthesized_qualified_callee_is_admitted() {
    let src = "namespace llvm { namespace sys { template<class T> int f(T&); } }
using namespace llvm;
template<class T> void par(T v) { (sys::f)(v); }
template<class T> auto h(T v) -> decltype((sys::f)(v));
";
    let scratch = Scratch::new();
    for compat in [19u8, 22] {
        let file = scratch.write(&format!("wp5132-paren-{compat}.cpp"), src);
        parse_at_compat(&file, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let session = plain(fe);
            let tu = NsRef::Real(ast.tu);
            let sys = NsRef::Real(ns(ast, &["llvm", "sys"]));
            let body = callee(fe, src, "(sys::f)(v); }", "f)", 0);
            assert_eq!(ast.written_refs.get(body).held_by_mangled_type(), Some(false), "c{compat}");
            assert_eq!(respell_admissible(&session, body, 0, tu, false), Ok(vec![]), "c{compat}");
            let verdict =
                |rooted| spelled(fe, respell_admissible(&session, body, 1, sys, rooted), rooted);
            assert_eq!(verdict(false).as_deref(), Ok("llvm::sys::"), "c{compat}");
            assert_eq!(verdict(true).as_deref(), Ok("::llvm::sys::"), "c{compat}");
            assert_eq!(
                spelled(fe, respell_admissible_projected(&session, body, 1, true), true).as_deref(),
                Ok("::llvm::sys::"),
                "c{compat}"
            );
            assert_eq!(
                respell_admissible(&session, body, 1, tu, false),
                Err(RequalReason::DependentName),
                "c{compat}"
            );
            let held = callee(fe, src, "(sys::f)(v));", "f)", 0);
            assert_eq!(ast.written_refs.get(held).held_by_mangled_type(), Some(true), "c{compat}");
            assert_eq!(respell_admissible(&session, held, 0, tu, false), Ok(vec![]), "c{compat}");
            for rooted in [false, true] {
                assert_eq!(
                    respell_admissible(&session, held, 1, sys, rooted),
                    Err(RequalReason::DependentName),
                    "c{compat} rooted={rooted}"
                );
            }
        });
    }
}
