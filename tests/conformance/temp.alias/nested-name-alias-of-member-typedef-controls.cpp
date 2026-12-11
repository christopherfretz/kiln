// Controls for nested-name-alias-of-member-typedef-completes-class.cpp:
// shapes that reach a class template specialization through
// `typename Pick<...>::type` and were already accepted, because a
// dependent name or a written template-id completes the class, or because
// the alias names the current instantiation ([temp.dep.type]/1). Each
// selects IC specializations of its own, so none of them completes a class
// another one reads.
//@ expect: compile-ok
//@ strict-diags
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T, T V> struct IC {
  static constexpr T value = V;
  using value_type = T;
};

// Control: the selection through a struct wrapper, not an alias template.
template <class U> struct SelS {
  using type = typename Pick<__is_same(U, int), IC<int, 1>, IC<int, 2>>::type;
};
static_assert(SelS<long>::type::value == 2);

// Control: a member typedef named through the alias (a type-name before
// `::` in a type context, whose class is completed there).
template <class U>
using S3 = typename Pick<__is_same(U, int), IC<short, 12>, IC<long, 13>>::type;
static_assert(__is_same(S3<int>::value_type, short));
static_assert(__is_same(S3<char>::value_type, long));

// Control: the direct template-id.
static_assert(Pick<false, IC<int, 3>, IC<int, 4>>::type::value == 4);

// Control: a variable template, whose use of the alias is dependent.
template <class U>
using S5 = typename Pick<__is_same(U, int), IC<int, 5>, IC<int, 6>>::type;
template <class U> constexpr long sel_v = S5<U>::value;
static_assert(sel_v<int> == 5 && sel_v<void> == 6);

// Control: dependent uses in a class template and a function template,
// looked up at instantiation.
template <class U>
using S7 = typename Pick<__is_same(U, int), IC<int, 7>, IC<int, 8>>::type;
template <class T> struct User { static constexpr long v = S7<T>::value; };
template <class T> constexpr long f() { return S7<T *>::value; }
static_assert(User<int>::v == 7 && User<float>::v == 8 && f<int>() == 8);

// Control: an alias whose dependent argument selects the type, so the
// alias names a dependent type in the template.
template <class U> using K = typename Pick<true, IC<int, 9>, U>::type;
template <class T> constexpr int k() { return K<T>::value; }
static_assert(k<void>() == 9);

// Control: substitution failure, not a hard error, when the selected class
// lacks the member or is incomplete.
struct NoValue {};
template <class T> struct Inc;
template <class U>
using SelN = typename Pick<__is_same(U, int), IC<int, 10>, NoValue>::type;
template <class U>
using SelI = typename Pick<__is_same(U, int), IC<int, 11>, Inc<U>>::type;
template <class U> constexpr auto has_n(int) -> decltype(SelN<U>::value, 1) { return 1; }
template <class U> constexpr int has_n(long) { return 0; }
template <class U> constexpr auto has_i(int) -> decltype(SelI<U>::value, 1) { return 1; }
template <class U> constexpr int has_i(long) { return 0; }
static_assert(has_n<int>(0) == 1 && has_n<long>(0) == 0);
static_assert(has_i<int>(0) == 1 && has_i<long>(0) == 0);

// Control: naming a specialization through an alias does not instantiate
// it ([temp.inst]/2).
template <class T> struct Boom {
  static_assert(sizeof(T) == 0, "instantiated");
};
template <class U>
using SelBoom = typename Pick<__is_same(U, int), int, Boom<U>>::type;
SelBoom<long> *p = nullptr;
using Q = SelBoom<char>;

// Control: the current instantiation named through an alias template
// nests as that class.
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

// Control: member classes of a class template named through member alias
// templates, defined before and after the alias.
template <class T> struct O {
  struct In { static const int v = 1; };
  template <class U> using AI = In;
  struct Later;
  template <class U> using AL = Later;
  struct Later { static const int z = 3; };
  static const int w = AI<int>::v + AL<char>::z;
  int g() { return AI<T>::v + AL<int>::z; }
};
static_assert(O<int>::w == 4);
int g() { return O<long>().g(); }
