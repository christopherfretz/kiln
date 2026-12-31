// [temp.inst]/5: finding sizeof before alignof cannot qualify the assertion.
//@ expect: compile-fail
//@ std: c++23
//@ diag: 7 error "invalid application of 'alignof' to an incomplete type"
struct P;
template<class T> constexpr void check() {
  static_assert(alignof(T) > 0 && sizeof(T) > 0);
}
void g() { check<P>(); }
struct P {};
