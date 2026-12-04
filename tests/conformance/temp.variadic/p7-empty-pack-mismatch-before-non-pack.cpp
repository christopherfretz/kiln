// [temp.variadic]/7 (WP-4387): pack lengths are checked before substituting
// non-pack operands, so an empty pack paired with a non-empty pack diagnoses
// the length mismatch even when an invalid non-pack operand precedes both.
//@ expect: compile-fail
//@ strict-diags
//@ oracle: gcc
//@ diag: 17 error "pack expansion contains parameter packs 'Ts' and 'Us' that have different lengths (0 vs. 1)"
//@ diag: 19:21 note "in instantiation of template class 'M<int, L<>, L<int>>' requested here"
//@ diag: 24:35 error "pack expansion contains parameter packs 'Ts' and 'Us' that have different lengths (0 vs. 1)"
//@ diag: 26:14 note "in instantiation of function template specialization 'f<int, int>' requested here"
template <class...> struct L {};
template <class, class, class> struct F3 {};

template <class T, class A, class B> struct M;
template <class T, class... Ts, class... Us>
struct M<T, L<Ts...>, L<Us...>> {
  using U = L<F3<typename T::X, Ts, Us>...>;
};
M<int, L<>, L<int>> m1;

void sink(...);
template <class T, class... Ts, class... Us>
void f(L<Ts...>, L<Us...>) {
  sink(F3<typename T::X, Ts, Us>{}...);
}
void use() { f<int>(L<>{}, L<int>{}); }
