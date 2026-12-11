// [expr.prim.id.qual]/1, [temp.alias]/2, [temp.inst]/2: an alias template
// specialization before :: that names a class template specialization
// through a member typedef (`typename Pick<...>::type`) names that class,
// which is implicitly instantiated before the member name is looked up in
// it. Only the current instantiation ([temp.dep.type]/1) nests without
// completion; an alias naming an ordinary class does not.
// Each shape below selects IC specializations that nothing earlier in the
// file instantiates, so each one needs the completion on its own (the
// shapes that already worked are in
// nested-name-alias-of-member-typedef-controls.cpp).
//@ expect: compile-ok
//@ strict-diags
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T, T V> struct IC {
  static constexpr T value = V;
  static constexpr T get() { return V; }
  using value_type = T;
};

// A static data member.
template <class U>
using S1 = typename Pick<__is_same(U, int), IC<int, 1>, IC<int, 2>>::type;
static_assert(S1<long>::value == 2);
static_assert(S1<int>::value == 1);

// A member function.
template <class U>
using S2 = typename Pick<__is_same(U, int), IC<int, 3>, IC<int, 4>>::type;
static_assert(S2<char>::get() == 4);

// An alias of the alias.
template <class U>
using S4 = typename Pick<__is_same(U, int), IC<int, 7>, IC<int, 8>>::type;
template <class U> using S4B = S4<U *>;
static_assert(S4B<int>::value == 8);

// A non-dependent use in a class template, looked up at its definition.
template <class U>
using S5 = typename Pick<__is_same(U, int), IC<int, 9>, IC<int, 10>>::type;
template <class T> struct User { static constexpr long w = S5<double>::value; };
static_assert(User<int>::w == 10);

// A non-dependent use in a function template, looked up at its definition.
template <class U>
using S6 = typename Pick<__is_same(U, int), IC<int, 11>, IC<int, 12>>::type;
template <class T> constexpr long f() { return S6<char>::value; }
static_assert(f<int>() == 12);

// An alias with dependent arguments whose type does not depend on them,
// used in a function template and in a class template.
template <class U> using K3 = typename Pick<true, IC<int, 13>, int>::type;
template <class T> constexpr int k3() { return K3<T>::value; }
template <class U> using K4 = typename Pick<true, IC<int, 14>, int>::type;
template <class T> struct W { static const int v = K4<T>::value; };
static_assert(k3<void>() == 13 && W<int>::v == 14);
