template <class T> T dv();
struct S { int size; };
struct No {};
template <class T> constexpr auto f(T *) -> decltype((void)([]<class X>(X *p, int n = [](auto *q) -> decltype(q->size) { return 1; }((X *)nullptr))  { return 0; }(dv<T *>())), 0) { return 1; }
constexpr int f(...) { return 0; }
int a = f((S *)nullptr) + f((No *)nullptr);
