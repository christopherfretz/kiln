struct S {};
template <class P> concept C = true;
template <class T> using al = decltype([]<class X>(X) noexcept(noexcept([](auto q) requires C<decltype(q)> {}(X()))) { return 0; }(T()));
al<S> a;
