// [basic.def.odr]/10, [temp.inst]/5: a body instantiated from inside an
// unevaluated operand, for its deduced return type, is a function body like
// any other: what it names is odr-used and emitted, so the later call links
// (WP-5599).
//@ expect: run
//@ std: c++17
//@ exit: 42
template <class T> struct X { static const int m; };
template <class T> const int X<T>::m = sizeof(T) * 5;
template <class T> int plain(T t) { return static_cast<int>(t); }
template <class T> const int *addr() { return &X<T>::m; }
template <class T> auto f() {
  struct L { int g() const { return plain<T>(T(2)); } };
  return [](const int *p) { return *p + L{}.g(); }(addr<T>()) + X<long long>::m / 2;
}
using R = decltype(f<int>());
static_assert(sizeof(R) == sizeof(int));
int main() { return f<int>(); }
