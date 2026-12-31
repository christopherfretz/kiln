// [temp.inst]/5: a class-scope explicit specialization stays eager.
//@ expect: compile-fail
//@ std: c++23
//@ diag: 8 error "invalid application of 'sizeof' to an incomplete type"
struct P;
template<class T> struct A {
  template<class> static constexpr void m();
  template<> constexpr void m<int>() { static_assert(sizeof(T) > 0); }
};
void g() { A<P>::m<int>(); }
struct P {};
