//! [`Oven::static_init`] asked for the verdict and the fallback fold in one
//! call, as sema and code generation ask about a variable that has no
//! verdict at its declaration (spec/ast.md §25.1, WP-5584).

mod common;
use common::*;

use kiln_oven::{Budget, Oven, StaticInitEval};

const SRC: &str = "const double cd = 2.5;
struct S { double d; int k; };
S constant = {1.0, 1};
S noted = {1.0 / 0.0, 1};
S lax = {cd, 1};
";

fn answer(level: u32, name: &str, refolds: bool, fallback: bool) -> StaticInitEval {
    let mut tu = Tu::new(SRC);
    let mut oven = Oven::new(Budget::default());
    oven.set_clang_compat(level);
    let var = tu.names[name];
    let init = tu.ast.decls.var(var).and_then(|v| v.init).expect("initializer");
    oven.static_init(&mut tu.bridge(), init, var, refolds, fallback)
}

/// An initializer whose evaluation divides by zero is folded again whatever
/// `refolds` says; one that has no value in a constant context only with it.
#[test]
fn verdict_and_fallback_in_one_call() {
    use StaticInitEval::{Constant, Folded, NotConstant, Noted};
    for level in [22, 19] {
        for refolds in [false, true] {
            for fallback in [false, true] {
                let r = answer(level, "constant", refolds, fallback);
                assert!(matches!(r, Constant(_)), "{level} {refolds} {fallback}: {r:?}");
            }
            let r = answer(level, "noted", refolds, true);
            assert!(matches!(r, Folded(_)), "{level} {refolds}: {r:?}");
        }
        assert_eq!(answer(level, "noted", false, false), Noted, "{level}");
        // One that is folded again whatever made it fail: no reason kept.
        let r = answer(level, "noted", true, false);
        assert!(matches!(r, NotConstant(_)), "{level}: {r:?}");
        let r = answer(level, "lax", false, true);
        assert!(matches!(r, NotConstant(_)), "{level}: {r:?}");
        let r = answer(level, "lax", true, true);
        assert!(matches!(r, Folded(_)), "{level}: {r:?}");
    }
}
