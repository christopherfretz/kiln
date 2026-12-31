// [temp.inst]/5: constructors keep their point of instantiation.
// Use separate types. Folding the global initializer can itself
// force a delayed check, while the automatic object needs no fold.
//@ expect: compile-fail
//@ std: c++23
//@ diag: 10 error "invalid application of 'sizeof' to an incomplete type 'P'"
//@ diag: 10 error "invalid application of 'sizeof' to an incomplete type 'Q'"
struct P; struct Q;
template<class T> struct A {
  constexpr A() { static_assert(sizeof(T) > 0); }
};
A<P> a;
void g() { A<Q> b; }
struct P {};
struct Q {};
