struct S {};
template <class T> using al = decltype([](auto) { struct L {}; return 0; }(T()));
al<S> a;
