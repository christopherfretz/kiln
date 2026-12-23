struct S { int size; };
template <int = 0> struct D0 {};
template <class T, template <decltype([](auto *q) -> decltype(q->size) { return 1; }((T *)nullptr))> class TT = D0> constexpr int f(T *) { return 1; }
constexpr int f(...) { return 0; }
constexpr int b = f((int *)nullptr);
