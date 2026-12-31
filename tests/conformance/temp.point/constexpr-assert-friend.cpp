// [temp.inst]/5: a non-template friend is a namespace function.
//@ expect: compile-fail
//@ std: c++23
//@ diag: 7 error "invalid application of 'sizeof' to an incomplete type"
struct P;
template<class T> struct A {
  friend constexpr void fr(A) { static_assert(sizeof(T) > 0); }
};
void g() { fr(A<P>{}); }
struct P {};
