// The rows (spec/ast.md §18.9.1) of the qualifier of `a->N::B::m()` on an array of the
// current instantiation. The class of the elements is `C`, which has a dependent base, so
// that is what the definition's rows of `N` and `B` name as the reason why an
// instantiation can find others: `def-only=dependent-base,base=yes`, not
// `dependent-object` with an unknown base (WP-5792).
//@ args: --target=x86_64-unknown-linux-gnu
//@ written-refs: member-qualifier-array-object.refs
struct B1 { int m(); };
namespace N { using B = B1; }
template <class T> struct C : T {
  int f() { C a[1]; return a->N::B::m(); }
};
