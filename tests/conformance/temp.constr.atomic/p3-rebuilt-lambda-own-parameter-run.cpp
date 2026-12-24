// [temp.constr.atomic]/3: the constraint of a lambda in the `noexcept`, or in
// the body, of a generic lambda in a template names the lambda's own parameter
// `q`. The argument has another size than the outer one, so the answer shows
// which was read. kiln stopped with an internal error, for `in_body` at level
// 19 only (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
template <int N> struct S {
  char c[N];
  using next = S<N + 1>;
};
struct R1 {
  char c[10];
};
struct R2 {
  char c[20];
};
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <class P> concept Two = sizeof(P) == 2;

// `q` has the outer argument's type.
template <class T> bool same(T) {
  return noexcept([]<class X>(X) noexcept(noexcept(Over{[](auto q) noexcept requires Two<decltype(q)> {}, [](...) {}}(X()))) {}(T()));
}
// `q` has the next one's.
template <class T> bool next(T) {
  return noexcept([]<class X>(X) noexcept(noexcept(Over{[](auto q) noexcept requires Two<decltype(q)> {}, [](...) {}}(typename X::next()))) {}(T()));
}
template <class T> int in_body(T) {
  return [](auto x) { return sizeof(Over{[](auto q) requires Two<decltype(q)> { return R1(); }, [](...) { return R2(); }}(x)); }(T());
}
template <class T> int in_body_next(T) {
  return [](auto x) { return sizeof(Over{[](auto q) requires Two<decltype(q)> { return R1(); }, [](...) { return R2(); }}(typename decltype(x)::next())); }(T());
}

int main() {
  if (same(S<1>()))
    return 1;
  if (!same(S<2>()))
    return 2;
  if (!next(S<1>()))
    return 3;
  if (next(S<2>()))
    return 4;
  if (in_body(S<1>()) != 20)
    return 5;
  if (in_body(S<2>()) != 10)
    return 6;
  if (in_body_next(S<1>()) != 10)
    return 7;
  if (in_body_next(S<2>()) != 20)
    return 8;
  return 0;
}
