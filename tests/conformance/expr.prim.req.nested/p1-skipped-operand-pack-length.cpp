// [temp.variadic]/8: the packs of a skipped operand and of the one that
// decides must have one length (WP-5771).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 11:11 error "pack expansion contains parameter packs 'A' and 'B' that have different lengths (1 vs. 2)"
//@ diag: 14:10 note "in instantiation of function template specialization 'f<int, int, int>' requested here"
template <class...> struct L {};

template <class... A, class... B>
constexpr bool f(L<A...>, L<B...>) {
  return (... || requires { requires sizeof(A) == 99 && sizeof(B) > 0; });
}

bool b = f(L<int>(), L<int, int>());
