template <class P> concept C = true;
template <class T> auto g(T) {
  return []<class X>(X) noexcept(noexcept([](auto q) requires C<decltype(q)> {}(X()))) { return 0; }(T());
}
int a = g(0);
