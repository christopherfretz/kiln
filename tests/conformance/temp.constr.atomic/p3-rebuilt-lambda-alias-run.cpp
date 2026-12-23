// [temp.constr.decl]/3, [temp.constr.atomic]/3: the forms of
// p3-rebuilt-lambda-forms.cpp compiled to code and run: a constrained generic
// lambda in the noexcept-specifier of the generic lambda that an alias
// template's decltype, a variable template, a member initializer and a function
// template call. kiln stopped with "still value-dependent after substitution"
// (WP-5697). `Has<Q *>` names the type: a constraint that names the parameter
// (`Has<decltype(q)>`) has no mangling in kiln yet.
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 22 finds the constraint of ex<N> satisfied and returns 3; clang 19 crashes on Al
struct S {
  int size;
};
struct N {};
struct R1 {
  char c[10];
};
struct R2 {
  char c[20];
};
template <class P> concept Has = requires(P p) { p->size; };
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;

template <class T> using Al = decltype([]<class X>(X *p) noexcept(sizeof([]<class Q>(Q *q) requires Has<Q *> { return 1; }((X *)nullptr)) != 0) { return 0; }((T *)nullptr));
Al<S> a = 7;
template <class T> bool ex = noexcept([]<class X>(X *) noexcept(sizeof(Over{[]<class Q>(Q *) requires Has<Q *> { return R1(); }, [](const void *) { return R2(); }}((X *)nullptr)) == 10) { return 0; }((T *)nullptr));
template <class T> struct Member {
  int n = []<class X>(X *) noexcept(noexcept([]<class Q>(Q *) noexcept requires Has<Q *> { return 1; }((X *)nullptr))) { return 5; }((T *)nullptr);
};
template <class T> int call(T *t) {
  return []<class X>(X *x) noexcept(sizeof([]<class Q>(Q *) requires Has<Q *> { return R1(); }((X *)nullptr)) == 10) { return x->size; }(t);
}

int main() {
  S s{3};
  if (a != 7 || sizeof(a) != sizeof(int))
    return 1;
  if (!ex<S>)
    return 2;
  if (ex<N>)
    return 3;
  if (Member<S>().n != 5)
    return 4;
  if (call(&s) != 3)
    return 5;
  return 0;
}
