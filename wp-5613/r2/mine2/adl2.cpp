namespace n { struct S {}; int hit(S, int); }
template <class T> auto f(T t) -> decltype([](auto x) -> decltype(hit(x)) { return hit(x); }(t)) { return {}; }
template <class T> long f(T, ...) { return 1; }
long a = f(n::S{});
namespace n { int hit(S, int, int); }
long b = f(n::S{});
template <class T> long g(T t) { return f(t); }
long c = g(n::S{});
