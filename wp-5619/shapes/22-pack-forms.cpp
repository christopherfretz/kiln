// packs: auto, constexpr, empty, types' sizes, braced, in a lambda
struct S { int a; constexpr S(int x) : a(x) {} };
template <class... T> int a(T... t) { int r = 0; template for (auto v : {t...}) { r += v; } return r; }
template <int... I> int b() { int r = 0; template for (constexpr auto v : {I...}) { r += v; } return r; }
template <class... T> int c(const T &...t) { int r = 0; template for (const auto &v : {t...}) { r += v; } return r; }
template <class... T> int d() { int r = 0; template for (auto v : {sizeof(T)...}) { r += (int)v; } return r; }
template <class... T> int e(T... t) { int r = 0; template for (S v : {{t}...}) { r += v.a; } return r; }
template <class... T> int g(T... t) { return [&](auto... q) { int r = 0; template for (auto v : {q..., t...}) { r += v; } return r; }(1, 2); }
int u = a() + a(1, 2) + b<>() + b<1, 2>() + c(1, 2) + d<int, char>() + e(1, 2) + g(3, 4);
