// [dcl.attr.deprecated]/4, [temp.alias] (WP-4866): alias template declarations
// (member and namespace-scope) discard delayed deprecation diagnostics from
// their template-head and type-id, matching clang 19 and 22, while non-template
// aliases still warn and instantiating a deprecated alias template or a
// dependent deprecated type behind an alias template still diagnoses.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 45:16 warning "'Old' is deprecated: x"
//@ diag: 26:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 47:20 warning "'Old' is deprecated: x"
//@ diag: 26:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 52:4 warning "'B' is deprecated: b"
//@ diag: 31:46 note "'B' has been explicitly marked deprecated here"
//@ diag: 53:4 warning "'B2' is deprecated: b2"
//@ diag: 32:34 note "'B2' has been explicitly marked deprecated here"
//@ diag: 54:1 warning "'NB' is deprecated: nb"
//@ diag: 39:30 note "'NB' has been explicitly marked deprecated here"
//@ diag: 66:10 warning "'B' is deprecated: cb"
//@ diag: 63:33 note "'B' has been explicitly marked deprecated here"
//@ diag: 71:23 warning "'P<int>' is deprecated: p"
//@ diag: 73:6 note "in instantiation of template type alias 'DP' requested here"
//@ diag: 69:28 note "'P<int>' has been explicitly marked deprecated here"
//@ diag: 71:23 warning "'P<int>' is deprecated: p"
//@ diag: 74:23 note "in instantiation of template type alias 'DP' requested here"
//@ diag: 69:28 note "'P<int>' has been explicitly marked deprecated here"
struct [[deprecated("x")]] Old {};
[[deprecated("k")]] constexpr int K = 1;

struct S {
    template<class T> using A = Old;
    template<class T> using B __attribute__((deprecated("b"))) = Old;
    template<class T> using B2 [[deprecated("b2")]] = Old;
    template<class T = Old> using C = T;
    template<int N = K> using D = int;
    template<class T> requires (K > 0) using E = int;
};

template<class T> using NA = Old;
template<class T> using NB [[deprecated("nb")]] = Old;
template<class T = Old> using NC = T;
template<int N = K> using ND = int;
template<class T> requires (K > 0) using NE = int;

// Non-template aliases still warn.
using Direct = Old;
struct NonTmpl {
    using Member = Old;
};

// Uses of non-dependent alias templates: only deprecated aliases warn.
S::A<int> g1;
S::B<int> g2;
S::B2<int> g2b;
NB<int> g3;
S::C<> g4;
[[deprecated]] S::B<int> suppressed_g;
void use_non_dep() { S::A<int> l1; (void)l1; }
[[deprecated]] void suppressed_f() { S::B<int> l2; (void)l2; }

// Instantiated member alias template of a class template.
template<class U> struct CT {
    template<class T> using A = Old;
    template<class T> using B [[deprecated("cb")]] = Old;
};
CT<int>::A<int> ca;
CT<int>::B<int> cb;

// Dependent deprecated class template behind a member alias template still warns.
template<class T> struct [[deprecated("p")]] P {};
struct Dep {
    template<class T> using DP = P<T>;
};
Dep::DP<int> dp1;
void use_dep() { Dep::DP<int> dp2; (void)dp2; }
