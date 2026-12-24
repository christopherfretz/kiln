//! WP-5908: what the body of a specialization of a friend function template
//! may access ([class.friend]/7, [class.access.nest]/1, [temp.friend]/1).
//!
//! A friend function defined in a class nested in `O` has the access of `O`
//! too: its body is in the class. That is a fact about the body. An explicit
//! specialization, and an instantiation of a definition written outside the
//! class, are at namespace scope and have the access of the class that
//! befriends the template alone.

#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::Command;

/// Accepted.
const Y: bool = true;
/// Rejected.
const N: bool = false;

/// Name, whether kiln accepts it, what clang 22, clang 19, g++ 14 and g++ 16.1
/// do, and the program. `g_` must stay accepted; `r_` (explicit
/// specializations) and `q_` (implicit instantiations of a body written
/// outside) use `O` from outside; `sig_` have the access in the signature;
/// `v_` depend on which declaration of the template is first. Where the
/// template is first declared outside and the body is a friend's, kiln goes
/// with clang 22: clang 19 and g++ accept a dependent access there.
/// `sig_priv_requires_out` goes with clang 22 at both levels: clang 19 and
/// g++ reject the access in the trailing requires-clause.
#[rustfmt::skip]
const PROGRAMS: &[(&str, bool, [bool; 4], &str)] = &[
    ("g_body_in_friend", Y, [Y, Y, Y, Y], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend int f(U, A) { Priv q; return s + p + q.v; } }; }; int x = f(1, O::A{});"),
    ("g_body_in_friend_dep", Y, [Y, Y, Y, Y], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: private: template<class T> struct M { typedef T t; }; public: struct A { template<class U> friend int f(U, A) { typename M<U>::t t{}; return O::s; } }; }; int x = f(1, O::A{});"),
    ("g_body_in_friend_redeclared", Y, [Y, Y, Y, Y], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend int f(U, A) { return s; } }; }; template<class U> int f(U, O::A); int x = f(1, O::A{});"),
    ("g_body_in_friend_inst", Y, [Y, Y, Y, Y], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend int f(U, A) { return s; } }; }; template<class U> int f(U, O::A); template int f(int, O::A);"),
    ("g_body_in_friend_lambda", Y, [Y, Y, Y, Y], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend int f(U, A) { return [](auto k) { Priv q; return s + q.v; }(U{}); } }; }; int x = f(1, O::A{});"),
    ("g_body_in_friend_local", Y, [Y, Y, Y, Y], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend int f(U, A) { struct L { Priv q; int m = s; int g() { return p; } }; return L{}.g(); } }; }; int x = f(1, O::A{});"),
    ("g_body_in_friend_auto", Y, [Y, Y, Y, Y], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend auto f(U, A) { return Priv{}; } }; }; auto x = f(1, O::A{});"),
    ("g_body_in_friend_defarg", Y, [Y, Y, Y, Y], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend int f(U, A, int k = s) { return k; } }; }; int x = f(1, O::A{});"),
    ("g_body_in_friend_noexcept", Y, [Y, Y, Y, Y], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: static constexpr bool b = true; private: static constexpr bool c = true; public: struct A { template<class U> friend int f(U, A) noexcept(c && sizeof(U)) { return 1; } }; }; int x = f(1, O::A{});"),
    ("g_body_in_friend_classtmpl", Y, [Y, Y, Y, Y], "template<class T> class O { static int s; public: struct A { template<class U> friend int f(U, A) { return s; } }; }; int x = f(1, O<int>::A{});"),
    ("g_nontemplate_friend_classtmpl", Y, [Y, Y, Y, Y], "template<class T> class O { static int s; public: struct A { friend int f(T, A) { return s; } }; }; int x = f(1, O<int>::A{});"),
    ("g_outside_own", Y, [Y, Y, Y, Y], "class A { int x = 0; struct P {}; static int s; template<class U> friend int f(U, A); }; template<class U> int f(U, A a) { A::P p; return a.x + A::s; } template<> int f(int, A a) { A::P p; return a.x + A::s; } int y = f(1, A{}) + f(2L, A{});"),
    ("g_outside_own_local", Y, [Y, Y, Y, Y], "class A { int x = 0; static int s; template<class U> friend int f(U, A); }; template<class U> int f(U, A); template<> int f(int, A a) { struct L { int g(A b) { return b.x + A::s; } int m = A::s; }; return L{}.g(a); }"),
    ("g_outside_own_lambda", Y, [Y, Y, Y, Y], "class A { int x = 0; static int s; template<class U> friend int f(U, A); }; template<class U> int f(U, A); template<> int f(int, A a) { return [&](auto k) { return a.x + A::s + k; }(1); }"),
    ("g_outside_own_auto", Y, [Y, Y, Y, Y], "class A { struct P {}; template<class U> friend auto f(U, A); }; template<class U> auto f(U, A) { return A::P{}; } template<> auto f(int, A) { return A::P{}; } auto y = f(1, A{}); auto z = f(1L, A{});"),
    ("g_outside_own_trailing", Y, [Y, Y, Y, Y], "class A { struct P {}; template<class U> friend auto f(U, A) -> P; }; template<class U> auto f(U, A) -> A::P { return {}; } template<> auto f(int, A) -> A::P { return {}; }"),
    ("g_outside_own_static", Y, [Y, Y, Y, Y], "class A { static int s; template<class U> friend int f(U); }; template<class U> int f(U) { return 0; } template<> int f(int) { static int v = A::s; return v; }"),
    ("g_outside_own_nested", Y, [Y, Y, Y, Y], "struct O { class A { static int s; template<class U> friend int f(U); }; }; template<class U> int f(U) { return 0; } template<> int f(int) { return O::A::s; }"),
    ("g_befriended_by_outer", Y, [Y, Y, Y, Y], "class O { static int s; template<class U> friend int f(U); public: struct A { template<class U> friend int f(U); }; }; template<class U> int f(U) { return O::s; } template<> int f(int) { return O::s; }"),
    ("g_outer_befriends_spec", Y, [Y, Y, Y, Y], "template<class U> int f(U); class O { static int s; friend int f<int>(int); public: struct A { template<class U> friend int f(U); }; }; template<> int f(int) { return O::s; }"),
    ("g_spec_befriended_first", Y, [Y, Y, Y, Y], "struct A { template<class U> friend int f(U); }; template<class U> int f(U); class B { static int s; friend int f<int>(int); }; template<> int f(int) { return B::s; }"),
    ("g_spec_befriended_first_local", Y, [Y, Y, Y, Y], "struct A { template<class U> friend int f(U); }; template<class U> int f(U); class B { static int s; friend int f<int>(int); }; template<> int f(int) { struct L { int g() { return B::s; } }; return [] { return B::s; }() + L{}.g(); }"),
    ("g_spec_befriended_after", Y, [Y, Y, Y, Y], "struct A { template<class U> friend int f(U); }; template<class U> int f(U); template<> int f(int); class B { static int s; friend int f<int>(int); }; template<> int f(int) { return B::s; }"),
    ("g_two_friends", Y, [Y, Y, Y, Y], "class A { static int s; template<class U> friend int f(U); }; class B { static int s; template<class U> friend int f(U); }; template<class U> int f(U) { return A::s + B::s; } template<> int f(int) { return A::s + B::s; }"),
    ("g_derived_protected", Y, [Y, Y, Y, Y], "class A { protected: int x = 0; template<class U> friend int f(U); }; struct D : A { template<class U> friend int f(U); }; template<class U> int f(U) { return 0; } template<> int f(int) { D d; return d.x; }"),
    ("g_ns_spec", Y, [Y, Y, Y, Y], "namespace n { class A { static int s; template<class U> friend int f(U); }; template<class U> int f(U) { return 0; } } template<> int n::f(int) { return A::s; }"),
    ("g_member_class_friend", Y, [Y, Y, Y, Y], "class O { static int s; public: struct A { template<class> friend class P; }; template<class> friend class P; }; template<class T> class P {}; template<> class P<int> { int g() { return O::s; } };"),
    ("g_sig_only_return", Y, [Y, Y, Y, Y], "class O { template<class T> struct M { typedef T t; }; public: struct A { template<class U> friend typename M<U>::t f(U, A); }; }; using X = decltype(f(1, O::A{}));"),
    ("g_sig_only_noexcept", Y, [Y, Y, Y, Y], "class O { template<class T> struct M { static constexpr bool v = true; }; public: struct A { template<class U> friend int f(U, A) noexcept(M<U>::v); }; }; static_assert(noexcept(f(1, O::A{})));"),
    ("g_sig_only_requires", Y, [Y, Y, Y, Y], "class O { template<class T> struct M { static constexpr bool v = true; }; public: struct A { template<class U> friend int f(U, A) requires (M<U>::v); }; }; using X = decltype(f(1, O::A{}));"),
    ("g_sig_only_param", Y, [Y, Y, Y, Y], "class O { template<class T> struct M { typedef T t; }; public: struct A { template<class U> friend int f(U, A, typename M<U>::t); }; }; using X = decltype(f(1, O::A{}, 2));"),
    ("g_sig_head_default", Y, [Y, Y, Y, Y], "class O { template<class T> struct M { typedef T t; }; public: struct A { template<class U, class V = typename M<U>::t> friend int f(U, A) { return sizeof(V); } }; }; int x = f(1, O::A{});"),
    ("g_noexcept_body_in_friend_used", Y, [Y, Y, Y, Y], "class O { template<class T> struct M { static constexpr bool v = true; }; public: struct A { template<class U> friend int f(U, A) noexcept(M<U>::v) { return M<U>::v; } }; }; static_assert(noexcept(f(1, O::A{}))); int x = f(1, O::A{});"),
    ("g_defarg_dep", Y, [Y, Y, Y, Y], "class O { template<class T> struct M { static constexpr int v = 1; }; public: struct A { template<class U> friend int f(U, A, int k = M<U>::v) { return k; } }; }; int x = f(1, O::A{});"),
    ("g_redeclared_before_body", Y, [Y, Y, Y, Y], "class O { static int s; public: struct A; }; template<class U> int f(U, O::A); struct O::A { template<class U> friend int f(U, A) { return U::s + O::s; } };  struct Q { static int s; }; int x = f(Q{}, O::A{});"),
    ("g_redeclared_before_body_dep", N, [N, Y, Y, Y], "class O { static int s; public: struct A; operator int(); }; template<class U> int f(U, O::A); struct O::A { template<class U> friend int f(U, A) { return U::s; } }; int x = f(O{}, O::A{});"),
    ("v_other_friend_first", N, [N, N, Y, Y], "class O { static int s; public: struct A; operator int(); }; struct X { template<class U> friend int f(U, O::A); }; struct O::A { template<class U> friend int f(U, A) { return U::s; } }; int x = f(O{}, O::A{});"),
    ("v_redecl_after_body_dep", Y, [N, Y, Y, Y], "class O { static int s; public: struct A { template<class U> friend int f(U, A) { return U::s; } }; }; template<class U> int f(U, O::A); int x = f(O{}, O::A{});"),
    ("v_first_outside_used_twice", N, [N, Y, Y, Y], "class O { static int s; public: struct A; }; template<class U> int f(U, O::A); struct O::A { template<class U> friend int f(U, A) { struct L { int m = U::s; }; return L{}.m; } }; int x = f(O{}, O::A{});"),
    ("v_nontemplate", Y, [Y, Y, Y, Y], "class O { static int s; public: struct A; }; int f(int, O::A); struct O::A { friend int f(int, A) { return s; } }; int x = f(1, O::A{});"),
    ("v_friend_decl_then_out", N, [N, N, N, N], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend int f(U, A); }; }; template<class U> int f(U, O::A) { return U::s; } int x = f(O{}, O::A{});"),
    ("v_first_outside_inst", N, [N, Y, Y, Y], "class O { static int s; public: struct A; }; template<class U> int f(U, O::A); struct O::A { template<class U> friend int f(U, A) { return U::s; } }; template int f(O, O::A);"),
    ("r_plain", N, [N, N, N, N], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend int f(U); }; }; template<class U> int f(U) { return 0; } template<> int f(int) { return O::s; }"),
    ("r_auto", N, [N, N, N, N], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend auto f(U); }; }; template<class U> auto f(U) { return 0; } template<> auto f(int) { return O::s; }"),
    ("r_lambda", N, [N, N, N, N], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend int f(U); }; }; template<class U> int f(U) { return 0; } template<> int f(int) { return [] { return O::s; }(); }"),
    ("r_local", N, [N, N, N, N], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend int f(U); }; }; template<class U> int f(U) { return 0; } template<> int f(int) { struct L { int g() { return O::s; } }; return L{}.g(); }"),
    ("r_friend_has_body", N, [N, N, N, N], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend int f(U, A) { return s; } }; }; template<> int f(int, O::A) { return O::s; }"),
    ("r_spec_befriended_first", N, [N, N, N, N], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend int f(U); }; }; template<class U> int f(U); class B { static int s; friend int f<int>(int); }; template<> int f(int) { return B::s + O::s; }"),
    ("q_outside_dep_member", N, [N, N, N, N], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: private: template<class T> struct M { static int v; }; public: struct A { template<class U> friend int f(U); }; }; template<class U> int f(U) { return U::template M<int>::v; } int x = f(O{});"),
    ("q_outside_dep_static", N, [N, N, N, N], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend int f(U); }; }; template<class U> int f(U) { return U::s; } int x = f(O{});"),
    ("q_outside_dep_inst", N, [N, N, N, N], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend int f(U); }; }; template<class U> int f(U) { return U::s; } template int f(O);"),
    ("q_outside_dep_own", Y, [Y, Y, Y, Y], "class A { static int s; template<class U> friend int f(U); }; template<class U> int f(U) { return U::s; } int x = f(A{});"),
    ("q_outside_dep_auto", N, [N, N, N, N], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend auto f(U); }; }; template<class U> auto f(U) { return U::s; } auto x = f(O{});"),
    ("q_outside_dep_lambda", N, [N, N, N, N], "class O { struct Priv { int v = 0; }; static int s; protected: static int p; public: struct A { template<class U> friend int f(U); }; }; template<class U> int f(U) { return [](auto k) { return U::s + k; }(1); } int x = f(O{});"),
    ("sig_ret_out", Y, [Y, Y, Y, Y], "class O { struct M {}; public: struct A { template<class U> friend typename U::X f(U, A); }; }; struct B { using X = int; }; template<class U> typename U::X f(U, O::A) { return {}; } int x = f(B{}, O::A{});"),
    ("sig_priv_ret_out", N, [N, N, N, N], "class O { template<class U> struct D { using X = int; }; public: struct A { template<class U> friend typename O::D<U>::X f(U, A); }; }; template<class U> typename O::D<U>::X f(U, O::A) { return {}; } int x = f(1, O::A{});"),
    ("sig_priv_mem_ret_out", N, [N, N, N, N], "class O; template<class U> struct W { using X = O; }; class O { using M = int; public: struct A { template<class U> friend typename W<U>::X::M f(U, A); }; }; template<class U> typename W<U>::X::M f(U, O::A) { return {}; } int x = f(1, O::A{});"),
    ("sig_priv_mem_ret_only", Y, [Y, Y, N, N], "class O; template<class U> struct W { using X = O; }; class O { using M = int; public: struct A { template<class U> friend typename W<U>::X::M f(U, A); }; }; using Q = decltype(f(1, O::A{}));"),
    ("sig_priv_param_out", N, [N, N, N, N], "class O; template<class U> struct W { using X = O; }; class O { using M = int; public: struct A { template<class U> friend void f(U, A, typename W<U>::X::M); }; }; template<class U> void f(U, O::A, typename W<U>::X::M) { } void u() { f(1, O::A{}, 2); }"),
    ("sig_priv_noexcept_out", N, [N, N, N, N], "class O; template<class U> struct W { using X = O; }; class O { static const bool s = true; public: struct A { template<class U> friend void f(U, A) noexcept(W<U>::X::s); }; }; template<class U> void f(U, O::A) noexcept(W<U>::X::s) { } void u() { f(1, O::A{}); }"),
    ("sig_priv_requires_out", Y, [Y, N, N, N], "class O; template<class U> struct W { using X = O; }; class O { static const bool s = true; public: struct A { template<class U> friend void f(U, A) requires (W<U>::X::s); }; }; template<class U> void f(U, O::A) requires (W<U>::X::s) { } void u() { f(1, O::A{}); }"),
    ("sig_priv_head_default_out", N, [N, N, N, N], "class O; template<class U> struct W { using X = O; }; class O { using M = int; public: struct A { template<class U> friend void f(U, A); }; }; template<class U> void f(U, O::A) { typename W<U>::X::M m; (void)m; } void u() { f(1, O::A{}); }"),
    ("expl_priv_ret", Y, [Y, Y, N, N], "class O { using M = int; public: struct A { template<class U> friend U f(U, A); }; }; template<> O::M f(O::M, O::A) { return 1; }"),
    ("expl_own_param", Y, [Y, Y, Y, Y], "class O { using M = int; public: struct A { using P = M; template<class U> friend U f(U, A); }; }; template<> O::A::P f(O::A::P, O::A) { return 1; }"),
];

#[test]
fn only_a_body_in_the_class_has_the_access_of_the_enclosing_classes() {
    let d = scratch::scratch("friend_first_access");
    let mut wrong = Vec::new();
    for &(name, accepted, others, src) in PROGRAMS {
        std::fs::write(d.join("t.cpp"), format!("{src}\n")).unwrap();
        // One compiler at least agrees with kiln.
        assert!(others.contains(&accepted), "{name}");
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
                .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20", "-w", "-fsyntax-only"])
                .args([level, "t.cpp"])
                .current_dir(&d)
                .output()
                .unwrap();
            let err = String::from_utf8_lossy(&out.stderr);
            // The error is about access, or is the overload that access removes.
            let why = ["is a private member of", "no matching function for call to 'f'"];
            let ok = out.status.success() == accepted
                && (accepted
                    || out.status.code() == Some(1) && why.iter().any(|w| err.contains(w)));
            if !ok {
                wrong.push(format!("{name} {level}: {err}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
