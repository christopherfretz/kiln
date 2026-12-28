struct A { constexpr A() {} constexpr A(const A &) {} };
template <class X> struct R { const X &r; };
template <class T> constexpr int f(T t) {
  return [&](auto u) {
    T k = t;
    return requires { R<T>{{{k}}}; sizeof(u); } ? 1 : 2;
  }(1);
}
static_assert(f(A()) == 1);
