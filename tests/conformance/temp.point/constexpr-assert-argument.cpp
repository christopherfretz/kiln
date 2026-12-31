// [temp.point]/7: array, reference and pointer arguments, a defined
// primary and a primary with a partial specialization all stay eager.
// The second assertion exposes the point even when sizeof(T) succeeds.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 16:58 error "invalid application of 'sizeof'"
//@ diag: 17:56 error "invalid application of 'sizeof'"
//@ diag: 20:17 error "invalid application of 'sizeof'"
//@ diag: 24:17 error "invalid application of 'sizeof'"
//@ diag: 28:17 error "invalid application of 'sizeof'"
struct P;
template<class> struct Dep { using type = P; };
template<class> struct Box {};
template<class> struct F;
template<class T> struct F<T*> {};
template<class T> constexpr void array() { static_assert(sizeof(T) > 0); }
template<class T> constexpr void ref() { static_assert(sizeof(T) > 0); }
template<class T> constexpr void ptr() {
  static_assert(sizeof(T) > 0);
  static_assert(sizeof(typename Dep<T>::type) > 0);
}
template<class T> constexpr void primary() {
  static_assert(sizeof(T) > 0);
  static_assert(sizeof(typename Dep<T>::type) > 0);
}
template<class T> constexpr void partial() {
  static_assert(sizeof(T) > 0);
  static_assert(sizeof(typename Dep<T>::type) > 0);
}
void test() {
  array<P[2]>(); ref<P&>(); ptr<P*>(); primary<Box<P>>(); partial<F<P*>>();
}
struct P {};
