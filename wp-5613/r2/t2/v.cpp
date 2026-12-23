template <class T> T dv();
struct S { int size; };
template <class T> constexpr int V = sizeof([]<class X>(X *p)  { return [](auto *q) -> decltype([](X *) { return 1; }((X *)nullptr)) { return 0; }(p); }(dv<T *>()));
constexpr int a = V<S>;
