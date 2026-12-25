#pragma once
// Templates of ../p3-rebuilt-lambda-two-files-*-run.cpp (WP-5697).
template <class F> int use(F f) { return f(0); }
struct Other {
  int operator()(int) const { return 1; }
};
template <class T> inline auto defaults() {
  return []<class X, class D = decltype([](int) { X x; return 4; }), class E = decltype([](int) { X x; return 5; })>(X) { return use(D()) * 10 + use(E()); };
}
template <class T> inline auto constrained() {
  return []<class X, class D = decltype([](auto) requires (sizeof(X) < 9) { return 4; }), class E = decltype([](auto) requires (sizeof(X) < 9) { return 5; })>(X) { return use(D()) * 10 + use(E()); };
}
int other();
// The specializations in the order int, char, and in the other order.
#define FORWARD                                                          \
  int a = defaults<int>()(1);                                            \
  int b = defaults<int>().template operator()<char, Other>('a');         \
  int c = constrained<int>()(1);                                         \
  int d = constrained<int>().template operator()<char, Other>('a')
#define BACKWARD                                                         \
  int d = constrained<int>().template operator()<char, Other>('a');      \
  int c = constrained<int>()(1);                                         \
  int b = defaults<int>().template operator()<char, Other>('a');         \
  int a = defaults<int>()(1)
#define WRONG (a != 45 || b != 15 || c != 45 || d != 15)
