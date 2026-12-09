// [class.access], [temp.alias] (WP-4866): discarding delayed deprecation
// diagnostics on an alias template declaration must not discard `[class.access]`
// checks on its template-head or type-id. Clang leaves the `ParsingDeclRAIIObject`
// uncompleted for alias templates and accepts inaccessible names there; kiln
// rejects them (while still permitting friends).
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang discards delayed access checks along with deprecation checks on alias templates
//@ diag: 21:36 error "'T' is a private member of 'P'"
//@ diag: 15:23 note "implicitly declared private here"
//@ diag: 22:27 error "'T' is a private member of 'P'"
//@ diag: 15:23 note "implicitly declared private here"
//@ diag: 24:33 error "'T' is a private member of 'P'"
//@ diag: 15:23 note "implicitly declared private here"
class P { typedef int T; friend struct F; };
struct F {
    template<class U> using A = P::T;
};
F::A<int> ok;
struct S {
    template<class U> using A = P::T;
    template<class U = P::T> using B = U;
};
template<class U> using NA = P::T;
