// [basic.link]/15.4: in a module interface, a specialization with a TU-local
// template template argument, non-type template argument, or pack argument is
// TU-local, so a declaration naming it is an exposure.
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang 22 only warns
//@ strict-diags
//@ diag: 23:22 error "declaration of 'p1' exposes TU-local entity 'S<(anonymous namespace)::AT>'"
//@ diag: 24:23 error "declaration of 'p2' exposes TU-local entity 'S<(anonymous namespace)::AAT>'"
//@ diag: 25:23 error "declaration of 'p3' exposes TU-local entity 'V<&sv>'"
//@ diag: 26:30 error "declaration of 'p4' exposes TU-local entity 'Pack<int, (anonymous namespace)::AS>'"
export module M;
namespace {
template <class T> struct AT {};
template <class T> using AAT = T;
struct AS {};
}
static int sv = 1;
template <template <class> class TT> struct S {};
template <int *P> struct V {};
template <class... Ts> struct Pack {};

export inline S<AT> *p1;
export inline S<AAT> *p2;
export inline V<&sv> *p3;
export inline Pack<int, AS> *p4;
