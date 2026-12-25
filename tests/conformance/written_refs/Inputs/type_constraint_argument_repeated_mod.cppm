export module type_constraint_argument_repeated_mod;
export template <class T, int N> concept C = true;
export struct K { constexpr operator int() const { return 1; } };
export template <class Z> C<K{}> auto unused(Z z) { return z; }
export template <class Z> C<K{}> auto returned(Z z) {
  C<K{}> auto local = z;
  return local;
}
export template <class Z> auto trailing(Z z) -> C<K{}> auto { return *new C<K{}> auto(z); }
