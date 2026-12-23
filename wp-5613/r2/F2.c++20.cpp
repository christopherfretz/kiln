template <class T> T dv();
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)([]<class X, decltype([](X *) { return 0; }) = {}>(X *p) -> decltype(p->size) { return 0; }(dv<T *>())))> { static constexpr int v = 1; };
static_assert(P<int>::v == 0);
