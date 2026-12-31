// [temp.inst]/5: a local class in a function specialization stays eager.
//@ expect: compile-fail
//@ std: c++23
//@ skip(clang): clang 19 and 22 accept the call before the local class definition
//@ diag: 6 error "invalid application of 'sizeof' to an incomplete type"
template<class T> constexpr void check() { static_assert(sizeof(T) > 0); }
template<class T> void g() {
  struct L;
  check<L>();
  struct L {};
}
template void g<int>();
