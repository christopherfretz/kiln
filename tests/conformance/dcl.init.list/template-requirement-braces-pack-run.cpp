// [temp.variadic]: keep the expansion and the fold even when the first
// checked list precedes the only mention of the pack (WP-6441).
//@ expect: run
//@ std: c++20
//@ args: -Wno-many-braces-around-scalar-init
//@ skip(clang): clang gives 2 2 0 for the dependent return-type requirement
//@ stdout: 2 2 1
template <class T, class U> concept Same = __is_same(T, U);
template <class T, class U> int g(T, U);
int count(auto... x) { return sizeof...(x); }
extern "C" int printf(const char *, ...);
template <class... Ts> int f1(int i, Ts...) { return count(requires { { int{{i}} } -> Same<Ts>; }...); }
template <class T, class... Ts> int f2(int i, T t, Ts... ts) { return count(requires { g(t, int{{i}}); g(ts, 1); }...); }
template <class... Ts> int f3(int i, Ts...) { return (requires { { int{{i}} } -> Same<Ts>; } || ...); }
int main() { printf("%d %d %d\n", f1(1, 2, 3), f2(1, 1, 2, 3), f3(1, 2, 3)); }
