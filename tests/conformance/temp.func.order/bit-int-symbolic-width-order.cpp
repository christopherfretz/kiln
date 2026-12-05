// Symbolic _BitInt widths supply no deductions in partial ordering.
// [temp.deduct.partial], WP-4585.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
template<class T, T N> char select(_BitInt(N), T);
template<class T, class U, U M> long select(_BitInt(M), T);

template<class T> concept CanSelect = requires(T t) {
  select((_BitInt(4))0, t);
};
static_assert(!CanSelect<unsigned char>);
