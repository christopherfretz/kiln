// [temp.names]/5: in SFINAE, `p->template m<int>(1)` on a concrete class
// completes the class and fails when `m` is not a template without forcing
// instantiation of a non-template member function's deduced return type or
// exception specification (WP-5530).
//@ expect: compile-ok
//@ std: c++20

namespace sfn_auto {
template<class U> struct W {
  static auto m(U u) { return u.nope; }
};
template<class T> auto f(T* p, int) -> decltype(p->template m<int>(1)) { return 0; }
template<class T> long f(T*, long) { return 0; }
int use(W<int>* s) { return (int)f(s, 0); }
}

namespace exc_spec {
template<class U> struct W {
  static int m(int) noexcept(U::nope);
};
template<class T> auto f(T* p, int) -> decltype(p->template m<int>(1)) { return 0; }
template<class T> long f(T*, long) { return 0; }
int use(W<int>* s) { return (int)f(s, 0); }
}
