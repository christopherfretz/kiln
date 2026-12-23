template <class T> T dv();
struct S { int size; };
struct No {};
template <int N> struct K { static constexpr int v = N; };
template <class T, class U> concept Any = true;
template <int = 0> struct D0 {};
namespace n0 {
template <class T> constexpr auto f(T *) -> decltype((void)([]<class X>(X *p, [[gnu::aligned(sizeof([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)))]] int n = 0)  { return 0; }(dv<T *>())), 0) { return 1; }
constexpr int f(...) { return 0; }
constexpr int a = f((S *)nullptr), c = f((S *)nullptr);
constexpr int b = f((No *)nullptr), d = f((No *)nullptr);
}
namespace n1 {
template <class T> struct A : K<sizeof([]<class X>(X *p, [[gnu::aligned(sizeof([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)))]] int n = 0)  { return 0; }(dv<T *>()))> {};
A<S> a;

}
namespace n2 {
template <class T> constexpr int V = sizeof([]<class X>(X *p, [[gnu::aligned(sizeof([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)))]] int n = 0)  { return 0; }(dv<T *>()));
constexpr int a = V<S>;

}
namespace n3 {
template <class T> using al = decltype((void)([]<class X>(X *p, [[gnu::aligned(sizeof([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)))]] int n = 0)  { return 0; }(dv<T *>())), 0);
al<S> a = 0, b = 0;

}
namespace n4 {
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)([]<class X>(X *p, [[gnu::aligned(sizeof([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)))]] int n = 0)  { return 0; }(dv<T *>())))> { static constexpr int v = 1; };
constexpr int a = P<S>::v;
constexpr int b = P<No>::v;
}
namespace n5 {
template <class T, class = void> constexpr int V = 0;
template <class T> constexpr int V<T, decltype((void)([]<class X>(X *p, [[gnu::aligned(sizeof([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)))]] int n = 0)  { return 0; }(dv<T *>())))> = 1;
constexpr int a = V<S>;
constexpr int b = V<No>;
}
namespace n6 {
template <class T> struct P { static constexpr int v = 0; };
template <> struct P<decltype([]<class X>(X *p, [[gnu::aligned(sizeof([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)))]] int n = 0)  { return 0; }((S *)nullptr))> { static constexpr int v = 1; };
constexpr int a = P<int>::v;

}
namespace n7 {
template <class T> constexpr int V = 0;
template <> constexpr int V<K<sizeof([]<class X>(X *p, [[gnu::aligned(sizeof([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)))]] int n = 0)  { return 0; }((S *)nullptr))>> = []<class X>(X *p, [[gnu::aligned(sizeof([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)))]] int n = 0)  { return 0; }((S *)nullptr);

}
namespace n8 {
template <class U> struct M {
  template <class T> static constexpr auto f(T *) -> decltype((void)([]<class X>(X *p, [[gnu::aligned(sizeof([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)))]] int n = 0)  { return 0; }(dv<T *>())), 0) { return 1; }
  static constexpr int f(...) { return 0; }
};
constexpr int a = M<int>::f((S *)nullptr);
constexpr int b = M<int>::f((No *)nullptr), c = M<int>::f((No *)nullptr);
}
namespace n9 {
template <class U> struct M {
  template <class T, class = void> struct P { static constexpr int v = 0; };
  template <class T> struct P<T, decltype((void)([]<class X>(X *p, [[gnu::aligned(sizeof([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)))]] int n = 0)  { return 0; }(dv<T *>())))> { static constexpr int v = 1; };
};
constexpr int a = M<int>::P<S>::v;
constexpr int b = M<int>::P<No>::v;
}
