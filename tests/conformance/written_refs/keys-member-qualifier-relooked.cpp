// The first name of a member's qualifier, found as something else in the
// object's class (failed-deduction-member-qualifier-relooked.cpp), in the keys
// of the other kinds of substitution: each has a row for `A`, which the
// definition resolved (spec/ast.md §18.9.1, §18.14.11). A table with such keys
// is read back from a PCH (kiln_driver's written_refs_carry).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: keys-member-qualifier-relooked.refs

template <class T> T dv() noexcept;
struct A { int size; };
struct Z { char size; };
struct S : A, Z { using A = Z; };

template <class T> concept Has = sizeof(dv<T *>()->A::size) == 1;
template <class T> concept HasNot = sizeof(dv<T *>()->A::size) == 4;
static_assert(Has<S> && !HasNot<S>);

template <class T> using Size = decltype(dv<T *>()->A::size);
static_assert(sizeof(Size<S>) == 1);

template <class T, class U = decltype(dv<T *>()->A::size)> struct Default { U u; };
static_assert(sizeof(Default<S>) == 1);

template <class T, class U> struct Partial { static constexpr int v = 0; };
template <class T> struct Partial<T, decltype(dv<T *>()->A::size)> { static constexpr int v = 1; };
static_assert(Partial<S, char>::v == 1 && Partial<S, int>::v == 0);

template <int N> struct Base { static constexpr int v = N; };
template <class T> struct Derived : Base<sizeof(dv<T *>()->A::size)> {};
static_assert(Derived<S>::v == 1);

// A deduction and a concept that read an alias: the row is in the alias's key.
template <class T> auto through(int) -> decltype(sizeof(Size<T>), T::nope);
template <class T> char through(...);
static_assert(sizeof(through<S>(0)) == 1);
template <class T> concept HasSize = sizeof(Size<T>) == 1;
static_assert(HasSize<S>);

// A constraint of a member partial specialization, which reads the enclosing
// class's parameter.
template <class T> struct Outer {
  template <class U, class = void> struct In { static constexpr int v = 0; };
  template <class U> requires (sizeof(dv<U *>()->A::size) == sizeof(T))
  struct In<U, void> { static constexpr int v = 1; };
};
static_assert(Outer<char>::In<S>::v == 1);

// The constraint of a generic lambda. Written in a template, its key has no
// recorded region, so only the form of the name says that the row can be there.
constexpr auto lambda = []<class T>(T *) requires (sizeof(dv<T *>()->A::size) == 1) { return 0; };
static_assert(lambda(static_cast<S *>(nullptr)) == 0);
template <class> constexpr int in_template() {
  return []<class T>(T *) requires (sizeof(dv<T *>()->A::size) == 1) { return 0; }(static_cast<S *>(nullptr));
}
static_assert(in_template<int>() == 0);
// A template declared twice makes the check read a copy of the whole table, by
// the reader of a PCH: the keys above are in it.
template <class T> auto twice(int) -> decltype(dv<T *>()->A::size);
template <class T> auto twice(int) -> decltype(dv<T *>()->A::size) { return 0; }
static_assert(sizeof(twice<S>(0)) == 1);
