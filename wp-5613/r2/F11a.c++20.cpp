template <class T> T dv(); struct S { int size; };
template <class T, class = void> constexpr int V = 0;
template <class T> constexpr int V<T, decltype((void)([](auto *p) -> decltype(p->size) { return 0; }(dv<T *>())))> = 1;
static_assert(V<S> == 1 && V<int> == 0);
