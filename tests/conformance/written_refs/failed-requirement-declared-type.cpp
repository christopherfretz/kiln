// A name that fails in a requirement of a declared type leaves neither a row
// nor a stop when the substitution goes on past it (spec/ast.md 18.9.3,
// WP-6252). [expr.prim.req.general]/5, [expr.reflect].
//@ std: c++26
//@ args: -freflection -fkiln-written-ref-keys
//@ written-refs: failed-requirement-declared-type.refs
//@ skip(clang): clang does not implement P2996 reflection
struct N { int ok; };
struct S { int ok, size; };
int any(...);
template <class T> int f(int (*)[requires { ^^T::size; } ? 1 : 2]) { return 0; }
int x = f<N>(nullptr);
// `ok` stands before the failed requirement and behind the last one.
template <class T> struct D {
  int d[requires { T::ok; any(T::size, ^^T::ok); T::size; } ? 1 : 1 + sizeof(T::ok)];
};
D<N> n;
D<S> s;
static_assert(sizeof(n.d) == 5 * sizeof(int) && sizeof(s.d) == sizeof(int));
