struct S {};
template <class T> using al = decltype([]<class X>(X) noexcept(X::nope) { return 0; }(T()));
al<S> a;
