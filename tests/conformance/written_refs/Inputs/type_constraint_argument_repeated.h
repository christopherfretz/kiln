template <class T, int N> concept C = true;
struct K { constexpr operator int() const { return 1; } };
template <class Z> C<K{}> auto unused(Z z) { return z; }
template <class Z> C<K{}> auto returned(Z z) {
  C<K{}> auto local = z;
  return local;
}
template <class Z> auto trailing(Z z) -> C<K{}> auto { return *new C<K{}> auto(z); }
