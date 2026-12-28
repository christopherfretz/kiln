// [expr.prim.req.nested], [temp.dep.type]. Rebuilding the current instantiation still leaves T open.
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-5771 F21 follow-up, the rebuilt static member type differs from its declaration
//@ skip(gcc): GCC rejects this out-of-line definition too
template <bool> struct B {}; constexpr bool debug = false;
template <class T> struct C { static B<requires { requires debug && (sizeof(T) > 4); }> v; };
template <class T> B<requires { requires debug && (sizeof(T) > 4); }> C<T>::v;
void g() { (void)C<int>::v; }
