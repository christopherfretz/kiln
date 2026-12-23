template <class T> T dv();
struct S { int size; };
struct No {};
template <class T> constexpr auto f(T *) -> decltype((void)([]<class X>(X *p, int (&n)[sizeof([](auto *q) -> decltype(q->size) { return 1; }((X *)nullptr))] = *(int(*)[4])nullptr)  { return 0; }(dv<T *>())), 0) { return 1; }
constexpr int f(...) { return 0; }
constexpr int x = f((No *)nullptr)+f((S *)nullptr)+f((No *)nullptr);
