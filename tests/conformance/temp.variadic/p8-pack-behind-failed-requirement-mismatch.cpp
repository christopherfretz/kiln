// [temp.variadic]/8, /5: packs named only behind a failed requirement, or only
// in a discarded branch, still have to have one length, and a pattern that
// names no pack is still an error.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 30:55 error "pack expansion does not contain any unexpanded parameter packs"
//@ diag: 21:68 error "pack expansion contains parameter packs 'Us' and 'Ts' that have different lengths (2 vs. 1)"
//@ diag: 32:11 note "in instantiation of function template specialization 'both<X, Z, Z, Z>' requested here"
//@ diag: 24:74 error "pack expansion contains parameter packs 'Us' and 'Ts' that have different lengths (2 vs. 1)"
//@ diag: 33:11 note "in instantiation of function template specialization 'second<X, Z, Z, Z>' requested here"
//@ diag: 27:94 error "pack expansion contains parameter packs 'Us' and 'Ts' that have different lengths (2 vs. 1)"
//@ diag: 34:11 note "in instantiation of function template specialization 'branch<X, Z, Z, Z>' requested here"
template <class T> concept No = sizeof(T) == 99;
template <class T> concept Yes = true;
struct X {};
struct Z {};
template <class...> struct L {};
template <class... T> constexpr bool all(T... t) { return (t && ...); }

template <class T, class... Us, class... Ts> constexpr bool both(L<Us...>, L<Ts...>) {
  return (!requires { requires No<T>; sizeof(Us); sizeof(Ts); } && ...);
}
template <class T, class... Us, class... Ts> constexpr bool second(L<Us...>, L<Ts...>) {
  return (!requires { requires Yes<Us>; requires No<T>; sizeof(Ts); } && ...);
}
template <class T, class... Us, class... Ts> constexpr bool branch(L<Us...>, L<Ts...>) {
  return all([] { if constexpr (No<T>) return sizeof(Us) == sizeof(Ts); else return true; }()...);
}
template <class T, class... Ts> constexpr bool none() {
  return (!requires { requires No<T>; sizeof(T); } && ...);
}
bool b1 = both<X>(L<Z, Z>(), L<Z>());
bool b2 = second<X>(L<Z, Z>(), L<Z>());
bool b3 = branch<X>(L<Z, Z>(), L<Z>());
bool b4 = none<X, Z>();
