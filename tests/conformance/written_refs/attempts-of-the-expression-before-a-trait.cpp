// The place list of a key (spec/ast.md §18.14.12): an attempt belongs to the place of
// its own expression, also when a type trait is evaluated right after that
// expression and before its place is known (WP-5938).
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys
//@ min-oracle: 22
//@ written-refs: attempts-of-the-expression-before-a-trait.refs
template <class T> struct X;
template <class T> struct X<T *> { X &operator++(); T &operator*(); bool operator!=(const X &); };
template <class T> struct L { X<T *> begin(); X<T *> end(); };
template <class T> constexpr bool tv = __is_trivially_destructible(T);

// `*__begin` waits while the body is parsed. The first expression of the body is
// a trait: the variable template's own key, then the trait itself.
void through_variable(L<float> &l) { for (auto &i : l) { bool b = tv<float>; } }
void trait(L<char> &l) { for (auto &i : l) { bool b = __is_trivially_destructible(int); } }
template <class U> void in_template(L<U> &l) {
  for (auto &i : l) { bool b = __is_trivially_destructible(U); }
}
template void in_template(L<short> &);
// Controls: another expression, or a statement with one, comes first.
void control(L<long> &l) { for (auto &i : l) { bool b = 0 + __is_trivially_destructible(int); } }
template <class U> void control_in_template(L<U> &l) {
  int r = 0;
  for (auto &i : l) { r += 0; bool b = __is_trivially_destructible(U); }
}
template void control_in_template(L<unsigned> &);

// Another place that takes the attempts noted since a mark, with the same places as
// before: the bound's conversion waits when the allocation function is selected.
template <class T> struct E;
template <class T> struct E<T *> { using type = int; };
template <class T> struct Bound {
  template <class U, class = typename E<U *>::type> operator U() const;
};
int *array_new(Bound<int> c) { return new int[c]; }
