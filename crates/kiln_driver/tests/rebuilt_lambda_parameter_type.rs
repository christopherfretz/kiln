//! [temp.constr.atomic]/3: a lambda in the type of a non-type parameter of a
//! member template whose constraint names the member template's own parameter
//! (spec/sema-lambda.md §9, WP-5697).
//!
//! Not in tests/conformance, unlike the same forms in an alias and a variable
//! template (`p3-rebuilt-lambda-member-*-run.cpp`): the written-reference
//! verifier, which `xtask test --written-ref-keys-sweep` turns on, does not
//! end on such a parameter, as before WP-5697 (WP-6265). The key of the
//! closure spells the parameter that holds it, whose type is the closure.
//! These cases belong in tests/conformance once that is fixed.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::Command;

use scratch::scratch;

/// Values that fail both when a constraint is left unchecked and when it is
/// always false. `X` is read from the lambda's own first parameter, which is
/// a known limit (WP-6185): the last line has the answers it gives, where 4
/// and 1 are right.
const UNIT: &str = r"
template <class... L> struct Over : L... { using L::operator()...; };
template <class... L> Over(L...) -> Over<L...>;
template <class D> constexpr int call(D d) {
  if constexpr (requires { d(0); })
    return 1;
  else
    return 4;
}
template <class T> struct S {
  template <class X, decltype([](auto) requires (sizeof(X) == 9) { return 1; }) V = {}> static constexpr int no(X) { return call(V); }
  template <class X, decltype([](auto) requires (sizeof(X) == 4 || sizeof(X) == 1) { return 1; }) V = {}> static constexpr int either(X) { return call(V); }
  template <class X, decltype([]<class Q>(Q) requires (sizeof(X) == sizeof(T)) { return 1; }) V = {}> static constexpr int yes(X) { return call(V); }
  template <class X, decltype([](auto) requires (sizeof(X) == 1) { return 1; }) V = {}> static constexpr int narrow(X) { return call(V); }
  template <class X, decltype([](int) { return Over{[](auto) requires (sizeof(X) == 9) { return 1; }, [](...) { return 4; }}(0); }) V = {}> static constexpr int body_no(X) { return V(0); }
  template <class X, decltype([](int) { return Over{[](auto) requires (sizeof(X) < 9) { return 1; }, [](...) { return 4; }}(0); }) V = {}> static constexpr int body_yes(X) { return V(0); }
};
static_assert(S<int>::no(1) == 4 && S<int>::no('a') == 4);
static_assert(S<int>::either(1) == 1 && S<int>::either('a') == 1);
static_assert(S<int>::body_no(1) == 4 && S<int>::body_no('a') == 4);
static_assert(S<int>::body_yes(1) == 1 && S<int>::body_yes('a') == 1);
static_assert(S<int>::yes(1) == 1 && S<int>::narrow(1) == 4);
static_assert(S<int>::yes('a') == 1 && S<int>::narrow('a') == 4);
";

#[test]
fn a_constraint_in_a_parameter_type_is_checked() {
    let d = scratch("rebuilt-lambda-parameter-type");
    std::fs::write(d.join("t.cpp"), UNIT).unwrap();
    let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let o = Command::new(&kilnpp)
            .args([level, "-std=c++20", "-fsyntax-only", "t.cpp"])
            .current_dir(&d)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr);
        assert_eq!((o.status.code(), stderr.as_ref()), (Some(0), ""), "{level}");
    }
}
