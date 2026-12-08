// [class.access.general]/4, [temp.alias]: non-dependent private member names
// in a namespace-scope or member alias template's template-head,
// requires-clause, or type-id are access-checked in the enclosing context
// (while delayed deprecation diagnostics on alias templates are discarded).
// Clang 19/22 drop delayed access checks along with delayed deprecations in
// its uncompleted `ParsingTemplateParams` pool (docs/status/deviations.md,
// row 30, WP-4890); kiln enforces standard access checking.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang 19/22 drop delayed access checks on namespace-scope alias templates
//@ diag: 30:32 error "'P' is a private member of 'S'"
//@ diag: 25:11 note "implicitly declared private here"
//@ diag: 31:41 error "'Q' is a private member of 'S'"
//@ diag: 26:12 note "implicitly declared private here"
//@ diag: 32:23 error "'P' is a private member of 'S'"
//@ diag: 25:11 note "implicitly declared private here"
//@ diag: 33:32 error "'R' is a private member of 'S'"
//@ diag: 27:30 note "implicitly declared private here"
//@ diag: 34:32 error "'v' is a private member of 'S'"
//@ diag: 28:26 note "implicitly declared private here"
//@ diag: 36:37 error "'P' is a private member of 'S'"
//@ diag: 25:11 note "implicitly declared private here"
class S {
    using P = int;
    struct Q {};
    template<class T> struct R {};
    static constexpr int v = 1;
};
template<class T> using A = S::P;
template<class T> using B = typename S::Q;
template<class T = S::P> using C = T;
template<class T> using D = S::R<T>;
template<class T> requires (S::v > 0) using E = T;
struct H {
    template<class T> using MA = S::P;
};
A<int> a;
