// [temp.inst]/8: one additional statement, a nested assertion or an
// assertion on a different type keeps the original point.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 12:17 error "invalid application of 'sizeof'"
//@ diag: 17:17 error "invalid application of 'sizeof'"
//@ diag: 21:17 error "invalid application of 'sizeof'"
//@ diag: 25:19 error "invalid application of 'sizeof'"
//@ diag: 29:17 error "invalid application of 'sizeof'"
struct P;
template<class T> constexpr int value() {
  static_assert(sizeof(T) > 0);
  return sizeof(T);
}
template<class T> constexpr void helper() {}
template<class T> constexpr void call() {
  static_assert(sizeof(T) > 0);
  helper<T>();
}
template<class T> constexpr void destroy(T* p) {
  static_assert(sizeof(T) > 0);
  p->~T();
}
template<class T> constexpr void inner() {
  { static_assert(sizeof(T) > 0); }
}
template<class> struct Dep { using type = P; };
template<class T> constexpr void other() {
  static_assert(sizeof(typename Dep<T>::type) > 0);
}
void test(P* p) { value<P>(); call<P>(); destroy(p); inner<P>(); other<P>(); }
struct P {};
