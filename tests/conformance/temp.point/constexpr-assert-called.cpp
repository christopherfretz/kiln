// [expr.const]: the non-null branch needs the body before P is complete.
//@ expect: compile-fail
//@ std: c++23
//@ diag: 8:17 error "invalid application of 'sizeof' to an incomplete type 'P'"
//@ diag: 16:15 error "constexpr variable 'k' must be initialized by a constant expression"
struct P;
template<class T> constexpr void bad(T* p) {
  static_assert(sizeof(T) > 0);
  delete p;
}
template<class T> constexpr int f(T* p) {
  if (p) bad<T>(p);
  return 1;
}
extern P obj;
constexpr int k = f<P>(&obj);
struct P {};
