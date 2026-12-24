// A failed requirement of an accepted instantiation, without keys: a lookup
// that fails there has no `spec=` row and is no miss (spec/ast.md §18.9.3,
// §18.9.4). `T::sf->size` (e) is such a failure as well: it is an error for the
// missing call, and the `->` of the call kiln recovers it with is no row of
// the written one (WP-5897 concerns its row under a key).
//@ std: c++20
//@ written-refs: failed-attempt-arrow-unkeyed.refs

struct S { int size; };
struct F { static S *sf(); static S o; };

template <class T> bool a() { return requires { T::sf->nope; }; }
template <class T> bool b() { return requires { T::o->nope; }; }
template <class T> bool c() { return requires { T::nope; }; }
template <class T> bool d() { return requires { *T::o; }; }
template <class T> bool e() { return requires { T::sf->size; }; }

bool x = a<F>() || b<F>() || c<F>() || d<F>() || e<F>();
