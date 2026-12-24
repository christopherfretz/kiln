struct S {};
template <class T> using al = decltype([](auto) { return [](auto q) requires true { return 1; }(0); }(T()));
al<S> a;
