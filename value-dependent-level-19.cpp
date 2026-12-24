template <class P> concept C = true;
template <class T> auto g(T) {
  return [](auto x) { return sizeof([](auto q) requires C<decltype(q)> { return 1; }(x)); }(T());
}
auto a = g(0);
