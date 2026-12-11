// [expr.prim.id.qual]/1, [temp.alias]/2, [temp.inst]/2: an alias template
// specialization before :: that names a class template specialization
// through a member typedef (`typename Pick<...>::type`) names that class,
// which is implicitly instantiated before the member name is looked up in
// it. Only the current instantiation ([temp.dep.type]/1) nests without
// completion; an alias naming an ordinary class does not.
//@ expect: compile-ok
//@ strict-diags
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T, T V> struct IC {
  static constexpr T value = V;
  static constexpr T get() { return V; }
  using value_type = T;
};
template <class U>
using SelA = typename Pick<__is_same(U, int), IC<int, 1>, IC<long, 2>>::type;
static_assert(SelA<long>::value == 2);
static_assert(SelA<int>::value == 1);
static_assert(SelA<char>::get() == 2);
static_assert(__is_same(SelA<int>::value_type, int));
static_assert(__is_same(SelA<short>::value_type, long));

// The same selection reached without an alias template.
template <class U> struct SelS {
  using type = typename Pick<__is_same(U, int), IC<int, 3>, IC<int, 4>>::type;
};
static_assert(SelS<long>::type::value == 4);
static_assert(Pick<false, IC<int, 5>, IC<int, 6>>::type::value == 6);

// An alias of the alias, and a variable template reading through it.
template <class U> using SelB = SelA<U>;
template <class U> using SelC = SelB<U *>;
static_assert(SelB<int>::value == 1 && SelC<int>::value == 2);
template <class U> constexpr long sel_v = SelA<U>::value;
static_assert(sel_v<int> == 1 && sel_v<void> == 2);

// Inside another template: a dependent use is looked up at instantiation,
// a non-dependent one at definition.
template <class T> struct User {
  static constexpr long v = SelA<T>::value;
  static constexpr long w = SelA<double>::value;
};
static_assert(User<int>::v == 1 && User<int>::w == 2 && User<float>::v == 2);
template <class T> constexpr long f() { return SelA<T>::value + SelA<char>::value; }
static_assert(f<int>() == 3 && f<long>() == 4);

// Substitution failure, not a hard error, when the selected class lacks the
// member or is incomplete.
struct NoValue {};
template <class T> struct Inc;
template <class U>
using SelN = typename Pick<__is_same(U, int), IC<int, 1>, NoValue>::type;
template <class U>
using SelI = typename Pick<__is_same(U, int), IC<int, 1>, Inc<U>>::type;
template <class U> constexpr auto has_n(int) -> decltype(SelN<U>::value, 1) { return 1; }
template <class U> constexpr int has_n(long) { return 0; }
template <class U> constexpr auto has_i(int) -> decltype(SelI<U>::value, 1) { return 1; }
template <class U> constexpr int has_i(long) { return 0; }
static_assert(has_n<int>(0) == 1 && has_n<long>(0) == 0);
static_assert(has_i<int>(0) == 1 && has_i<long>(0) == 0);

// Naming a specialization through an alias does not instantiate it.
template <class T> struct Boom {
  static_assert(sizeof(T) == 0, "instantiated");
};
template <class U>
using SelBoom = typename Pick<__is_same(U, int), int, Boom<U>>::type;
SelBoom<long> *p = nullptr;
using Q = SelBoom<char>;

// The current instantiation named through an alias template still nests
// as that class.
template <class T> struct E {
  static constexpr int tag = sizeof(T);
  using A = int;
  template <class U> using SelfT = E<U>;
  template <class U> using Same = E;
  static constexpr int a = SelfT<T>::tag;
  static constexpr int b = Same<long>::tag;
  typename SelfT<T>::A m = 0;
};
static_assert(E<int>::a == 4 && E<int>::b == 4 && E<short>::a == 2);

// An alias with dependent arguments naming a non-dependent class, and a
// member class of a class template named through a member alias template.
template <class U> using K = typename Pick<true, IC<int, 9>, U>::type;
template <class T> constexpr int k() { return K<T>::value; }
static_assert(k<void>() == 9);
template <class T> struct O {
  struct In { static const int v = 1; };
  template <class U> using AI = In;
  struct Later;
  template <class U> using AL = Later;
  struct Later { static const int z = 3; };
  static const int w = AI<int>::v + AL<char>::z;
  int f() { return AI<T>::v + AL<int>::z; }
};
static_assert(O<int>::w == 4);
int g() { return O<long>().f(); }
