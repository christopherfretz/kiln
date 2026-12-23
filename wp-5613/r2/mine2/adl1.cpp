// the same failed deduction from two points; a better/first candidate becomes visible in between
namespace n { struct S {}; }
template <class T> auto f(T t) -> decltype([](auto x) -> decltype(hit(x)) { return hit(x); }(t)) { return {}; }
template <class T> long f(T, ...) { return 1; }
long a = f(n::S{});
namespace n { int hit(S); }
long b = f(n::S{});
