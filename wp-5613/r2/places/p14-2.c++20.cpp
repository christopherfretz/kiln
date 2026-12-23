template <class T> T dv();
struct S { int size; };
struct No {};
template <int N> struct K { static constexpr int v = N; };
template <class T, class U> concept Any = true;
template <int = 0> struct D0 {};
namespace n0 {
template <class T> constexpr auto f(T *) -> decltype((void)([]<class X>(X *p)  { return [](auto *q) -> decltype([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)) { return 0; }(p); }(dv<T *>())), 0) { return 1; }
constexpr int f(...) { return 0; }
constexpr int a = f((S *)nullptr), c = f((S *)nullptr);

}
namespace n1 {
template <class T> struct A : K<sizeof([]<class X>(X *p)  { return [](auto *q) -> decltype([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)) { return 0; }(p); }(dv<T *>()))> {};
A<S> a;

}
namespace n2 {
template <class T> constexpr int V = sizeof([]<class X>(X *p)  { return [](auto *q) -> decltype([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)) { return 0; }(p); }(dv<T *>()));
constexpr int a = V<S>;

}
namespace n3 {
template <class T> using al = decltype((void)([]<class X>(X *p)  { return [](auto *q) -> decltype([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)) { return 0; }(p); }(dv<T *>())), 0);
al<S> a = 0, b = 0;

}
namespace n4 {
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)([]<class X>(X *p)  { return [](auto *q) -> decltype([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)) { return 0; }(p); }(dv<T *>())))> { static constexpr int v = 1; };
constexpr int a = P<S>::v;

}
namespace n5 {
template <class T, class = void> constexpr int V = 0;
template <class T> constexpr int V<T, decltype((void)([]<class X>(X *p)  { return [](auto *q) -> decltype([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)) { return 0; }(p); }(dv<T *>())))> = 1;
constexpr int a = V<S>;

}
namespace n6 {
template <class T> struct P { static constexpr int v = 0; };
template <> struct P<decltype([]<class X>(X *p)  { return [](auto *q) -> decltype([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)) { return 0; }(p); }((S *)nullptr))> { static constexpr int v = 1; };
constexpr int a = P<int>::v;

}
namespace n7 {
template <class T> constexpr int V = 0;
template <> constexpr int V<K<sizeof([]<class X>(X *p)  { return [](auto *q) -> decltype([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)) { return 0; }(p); }((S *)nullptr))>> = []<class X>(X *p)  { return [](auto *q) -> decltype([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)) { return 0; }(p); }((S *)nullptr);

}
namespace n8 {
template <class U> struct M {
  template <class T> static constexpr auto f(T *) -> decltype((void)([]<class X>(X *p)  { return [](auto *q) -> decltype([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)) { return 0; }(p); }(dv<T *>())), 0) { return 1; }
  static constexpr int f(...) { return 0; }
};
constexpr int a = M<int>::f((S *)nullptr);

}
namespace n9 {
template <class U> struct M {
  template <class T, class = void> struct P { static constexpr int v = 0; };
  template <class T> struct P<T, decltype((void)([]<class X>(X *p)  { return [](auto *q) -> decltype([]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)) { return 0; }(p); }(dv<T *>())))> { static constexpr int v = 1; };
};
constexpr int a = M<int>::P<S>::v;

}
