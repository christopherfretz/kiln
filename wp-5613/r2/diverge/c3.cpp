struct S { int x; };
template <class T> using al = decltype([](auto *p) -> decltype(p->nope) { return 0; }((T *)nullptr));
template <class T> constexpr int f(al<T> *) { return 1; }
template <class T> constexpr int f(...) { return 0; }
constexpr int a = f<S>(nullptr), b = f<S>(nullptr);
