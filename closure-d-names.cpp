struct A { int a[2]; };
template<class T> int g(T t) { return t(); }
template<class... T> struct S { static inline A h{g([] { return (int)sizeof(T); })...}; };
int x = S<int, char>::h.a[1];
