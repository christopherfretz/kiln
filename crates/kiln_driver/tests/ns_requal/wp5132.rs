//! WP-5132: a dependent call whose callee is qualified in a non-dependent
//! namespace (`sys::swapByteOrder(v)` with a dependent `v`). A qualified
//! name suppresses argument-dependent lookup (`[basic.lookup.argdep]/1`),
//! so the set its lookup finds at the template definition is final
//! (`[temp.dep.candidate]` applies to unqualified names only).

use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::RefRole;
use kiln_driver::{RequalReason, RequalSession, respell_admissible};

use super::{ns, parse, row};

/// Reduced from real code (public LLVM): a byte-order helper called
/// through `sys::` under `using namespace llvm;`.
const REPRO: &str = "namespace llvm { namespace sys { template<class T> void swapByteOrder(T&); } }
using namespace llvm;
template<class T> T getU(T v) { sys::swapByteOrder(v); return v; }
";

#[test]
fn repro_dependent_qualified_call_is_refused_today() {
    parse(REPRO, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let call = row(fe, REPRO.find("swapByteOrder(v)").unwrap(), RefRole::Expr);
        let tu = NsRef::Real(ast.tu);
        let sys = NsRef::Real(ns(ast, &["llvm", "sys"]));
        assert_eq!(
            respell_admissible(&session, call, 0, tu, false),
            Err(RequalReason::DependentName)
        );
        assert_eq!(
            respell_admissible(&session, call, 1, sys, false),
            Err(RequalReason::DependentName)
        );
        assert_eq!(
            respell_admissible(&session, call, 1, sys, true),
            Err(RequalReason::DependentName)
        );
    });
}
