struct S {};
template <class T> using al = decltype([](auto, int = 1) { return 0; }(T()));
al<S> a;
