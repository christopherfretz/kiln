// [expr.prim.req.nested], [temp.dep.type]. Rebuilding the current instantiation still leaves T open.
//@ expect: compile-fail
//@ std: c++20
//@ xfail(kiln): WP-5771 F21 follow-up, distinct member types are treated as the same
//@ diag: 8 error "redefinition of 'v' with a different type"
template <bool V> struct B { int i; };
template <class T> struct C { static B<requires { requires true; }> v; };
template <class T> B<requires { requires true || (sizeof(typename T::none) > 0); }> C<T>::v = {5};
int main() { return C<int>::v.i; }
