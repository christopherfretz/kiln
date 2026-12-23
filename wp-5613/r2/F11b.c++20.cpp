template <class T> T dv(); struct S { int size; };
template <class U> constexpr int call(U, ...) { return 0; }
template <class U> constexpr auto call(U u, int) -> decltype(u((int *)nullptr)) { return 1; }
template <class U> constexpr int W = 0;
template <> constexpr int W<decltype([](auto *p) -> decltype(p->size) { return 0; })> = call([](auto *p) -> decltype(p->size) { return 0; }, 0);
