template <class T> T dv();
struct S { int size; };
struct No {};
template <class T> constexpr auto f(T *) -> decltype((void)([]<class X>(X *p, [[gnu::aligned(sizeof([](auto *q) -> decltype(q->size) { return 1; }((X *)nullptr)))]] int n = 0)  { return 0; }(dv<T *>())), 0) { return 1; }
constexpr int f(...) { return 0; }
constexpr int x = f((S *)nullptr)+f((S *)nullptr)+f((No *)nullptr)+f((No *)nullptr);
