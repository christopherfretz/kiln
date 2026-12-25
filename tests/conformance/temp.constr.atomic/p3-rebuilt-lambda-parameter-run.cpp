// [temp.constr.atomic]/3, [expr.prim.lambda.closure]/3: a generic lambda in the
// noexcept-specifier of another one names the outer lambda's parameter `p`, of
// type S<2> *: in its body, default arguments, return type, constraint, and in
// the types of a local variable and a parameter. The `noexcept` is false when
// `p` is read with the inner argument, S<3>. kiln rejected these or read S<3>
// (WP-5697). The enclosing template's own `T *t` is known before both lambdas.
//@ std: c++20
//@ expect: run
//@ exit: 0
template <int N> struct S {
  char c[N];
  using next = S<N + 1>;
};
template <class T> bool body() {
  return noexcept([]<class X>(X *p) noexcept(sizeof([]<class Q>(Q *) { return S<sizeof(*p) * 5>(); }((typename X::next *)nullptr)) == 10) {}((typename T::next *)nullptr));
}
template <class T> bool default_arg() {
  return noexcept([]<class X>(X *p) noexcept(sizeof([]<class Q>(Q *, S<sizeof(*p) * 5> a = {}) { return a; }((typename X::next *)nullptr)) == 10) {}((typename T::next *)nullptr));
}
template <class T> bool default_type() {
  return noexcept([]<class X>(X *p) noexcept(sizeof([]<class Q, class V = S<sizeof(*p) * 5>>(Q *) { return V(); }((typename X::next *)nullptr)) == 10) {}((typename T::next *)nullptr));
}
template <class T> bool return_type() {
  return noexcept([]<class X>(X *p) noexcept(sizeof([]<class Q>(Q *) -> S<sizeof(*p) * 5> { return {}; }((typename X::next *)nullptr)) == 10) {}((typename T::next *)nullptr));
}
template <class T> bool constraint() {
  return noexcept([]<class X>(X *p) noexcept(sizeof([]<class Q>(Q *) requires(sizeof(*p) == 2 && sizeof(Q) == 3) { return S<10>(); }((typename X::next *)nullptr)) == 10) {}((typename T::next *)nullptr));
}
template <class T> bool local() {
  return noexcept([]<class X>(X *p) noexcept(sizeof([]<class Q>(Q *) requires(sizeof(*p) == 2) { decltype(p) r = nullptr; (void)r; return S<sizeof(*r) * 5>(); }((typename X::next *)nullptr)) == 10) {}((typename T::next *)nullptr));
}
template <class T> bool parameter() {
  return noexcept([]<class X>(X *p) noexcept(sizeof([]<class Q>(Q *, decltype(p) z = nullptr) requires(sizeof(*z) == 2) { return S<sizeof(*z) * 5>(); }((typename X::next *)nullptr)) == 10) {}((typename T::next *)nullptr));
}
template <class T> bool enclosing() {
  return noexcept([]<class X>(X *, T *t) noexcept(sizeof([]<class Q>(Q *) requires(sizeof(*t) == 1) { return S<sizeof(*t) * 10>(); }((typename X::next *)nullptr)) == 10) {}((typename T::next *)nullptr, (T *)nullptr));
}
template <class T> bool three() {
  return noexcept([]<class W>(W *w) noexcept(noexcept([]<class X>(X *x) noexcept(sizeof([]<class Q>(Q *) requires(sizeof(*w) == 2 && sizeof(*x) == 3 && sizeof(Q) == 4) { return 1; }((typename X::next *)nullptr)) != 0) {}((typename W::next *)nullptr))) {}((typename T::next *)nullptr));
}

int main() {
  if (!body<S<1>>())
    return 1;
  if (!default_arg<S<1>>())
    return 2;
  if (!default_type<S<1>>())
    return 3;
  if (!return_type<S<1>>())
    return 4;
  if (!constraint<S<1>>())
    return 5;
  if (!local<S<1>>())
    return 6;
  if (!parameter<S<1>>())
    return 7;
  if (!enclosing<S<1>>())
    return 8;
  if (!three<S<1>>())
    return 9;
  return 0;
}
