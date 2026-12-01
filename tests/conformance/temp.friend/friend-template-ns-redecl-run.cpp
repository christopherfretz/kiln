// [temp.friend]/1, [temp.inst]/4 (WP-3897): a friend function template
// defined in a class template redeclaring a namespace-scope declaration
// (before the class template, after it, or after the specialization), as well
// as a bodyless friend function template defined at namespace scope, must
// resolve and instantiate cleanly with both qualified and ADL calls.
//@ expect: run
//@ strict-diags
//@ stdout: 10 20 30 42
#include <cstdio>

namespace legacy {
template <class T> struct Q {
  template <class U> friend int f(const Q &, U) { return sizeof(T) > 4 ? 7 : 3; }
};
template <class U> int f(const Q<long> &, U);
inline Q<int> a;
inline Q<long> b;
} // namespace legacy

namespace before_cls {
template <class T> struct Q;
template <class U> int f(const Q<long> &, U);
template <class T> struct Q {
  template <class U> friend int f(const Q &, U) { return sizeof(T) > 4 ? 15 : 5; }
};
inline Q<int> a;
inline Q<long> b;
} // namespace before_cls

namespace after_inst {
template <class T> struct Q {
  template <class U> friend int f(const Q &, U) { return sizeof(T) > 4 ? 22 : 8; }
};
inline Q<int> a;
inline Q<long> b;
template <class U> int f(const Q<long> &, U);
} // namespace after_inst

namespace bodyless {
template <class T> struct Q {
  template <class U> friend int f(const Q &, U);
};
template <class U> int f(const Q<long> &, U);
inline Q<int> a;
inline Q<long> b;
template <class U> int f(const Q<long> &, U) { return 42; }
} // namespace bodyless

int main() {
  int r1 = legacy::f(legacy::b, 1) + f(legacy::a, 1);
  int r2 = before_cls::f(before_cls::b, 1) + f(before_cls::a, 1);
  int r3 = after_inst::f(after_inst::b, 1) + f(after_inst::a, 1);
  int r4 = bodyless::f(bodyless::b, 1);
  std::printf("%d %d %d %d\n", r1, r2, r3, r4);
  return 0;
}
