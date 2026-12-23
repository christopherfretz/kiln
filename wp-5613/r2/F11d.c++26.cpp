template <class T> T dv(); struct S { int size; };
template <class T> using al = decltype((void)([](auto *p) -> decltype(^^T::size) { return ^^T::size; }(dv<T *>())));
template <class T> constexpr int f(al<T> *) { return 1; }
template <class T> constexpr int f(...) { return 0; }
constexpr int q = f<int>(nullptr);
