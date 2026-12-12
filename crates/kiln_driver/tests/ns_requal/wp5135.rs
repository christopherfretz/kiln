//! WP-5135: qualifying a non-dependent unqualified call whose selection
//! argument-dependent lookup took part in ([basic.lookup.argdep],
//! [over.match], [namespace.memdef]/3). Reduced from real code a
//! refactoring client respells.

use super::*;

const REPRO: &str = concat!(
    "namespace llvm { struct Style {}; bool is_separator(char, Style); }\n",
    "void f(llvm::Style s) { is_separator('/', s); }\n",
);

fn session<'s, 'a>(fe: &'s FrontEnd<'a, '_>) -> RequalSession<'s, 'a> {
    RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE)
}

/// The call row of the unqualified callee written at the last `callee(`.
fn call(fe: &FrontEnd<'_, '_>, src: &str, callee: &str) -> WrittenRefId {
    let at = src.rfind(&format!("{callee}(")).unwrap_or_else(|| panic!("no call to {callee}"));
    row(fe, at, RefRole::Expr)
}

/// The repro: the selected `llvm::is_separator` is found only by
/// argument-dependent lookup. Qualifying it is refused today.
#[test]
fn qualifying_an_adl_selected_call_is_refused_today() {
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("test.cpp", REPRO);
        parse_at_compat(&path, REPRO, compat, |fe, _, _| {
            let s = session(fe);
            let r = call(fe, REPRO, "is_separator");
            let llvm = NsRef::Real(ns(fe.ast, &["llvm"]));
            assert_eq!(requal_admissible(&s, r, llvm, true), Err(RequalReason::HiddenEntity));
        });
    }
}
