// The written-reference table (spec/ast.md §18.9.3), the names of a destructor
// name's qualifier that the object's class supplies (WP-5792), when the access is
// an error: a name that the class's `N` has not is `(unresolved)`, without routes
// (it is looked up in a class, although `N` is a namespace at the definition), and
// each name has one row in a specialization, also when the destroyed type is
// not the named one.
//@ args: --target=x86_64-unknown-linux-gnu
//@ expect: compile-fail
//@ min-oracle: 22
//@ written-refs: spec-destructor-qualifier-object-class-errors.refs
//@ diag: 25 error "no type named 'C' in 'NoQ::N'"
//@ diag: 27 error "no type named 'B' in 'NoF::N'"
//@ diag: 29 error "no member named '~B2' in 'B1'"
//@ diag: 31 error "'N::B' (aka 'int') is not a class, namespace, or enumeration"
struct B1 {};
struct B2 {};
namespace N {
using B = B1;
using C = B1;
}  // namespace N
struct NoQ : B1, B2 { struct N { using B = B2; }; };
struct NoF : B1, B2 { struct N { using C = B2; }; };
struct Other : B1, B2 { struct N { using B = B1; using C = B2; }; };
struct Int : B1, B2 { struct N { using B = int; }; };
template <class T> void no_q(T *t) { t->N::B::~C(); }
template void no_q(NoQ *);
template <class T> void no_f(T *t) { t->N::B::~C(); }
template void no_f(NoF *);
template <class T> void other(T *t) { t->N::B::~C(); }
template void other(Other *);
template <class T> void not_class(T *t) { t->N::B::~B(); }
template void not_class(Int *);
