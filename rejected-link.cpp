struct S { int x; };
template <int> struct D {};
template <class T, template <decltype([](auto q) -> decltype(q.x) { return 1; }(T()))> class = D> int f(T);
int f(...);
int a = f(S()), b = f(0);
