namespace n { struct S {}; }
template <class T> auto f(T t) -> decltype([](auto x) requires requires { hit(x); } { return 1; }(t)) { return 1; }
template <class T> long f(T, ...) { return 1; }
long a = f(n::S{});
namespace n { char *hit(S, int); }
long b = f(n::S{});
namespace n { char *hit(S); }
long c = f(n::S{});
