// [temp.deduct.call]/1: a candidate whose trailing pack is in a non-deduced
// context (p1-non-deduced-pack-conversion.cpp) fails before its function
// type is formed when the pack has no element for each remaining argument,
// when nothing deduces an element, or when an argument does not convert to a
// pattern that depends on no template parameter (`Drop<P>`, CWG1391).
// `Hard` would be an error outside the immediate context, so each call below
// is valid only because the type is not formed. clang 19 and 22 agree. g++
// rejects them, except the calls that leave the pack no argument, those
// that deduce no `P` at all and those of `direct`.
//@ std: c++20
template <int N> struct R { char c[N]; };
template <class...> struct List {};
// Another element type for each call: `Hard` fails once per specialization.
template <int> struct E {};
template <class T> struct Box { using type = int; };
template <class T, class U> struct Two { using type = int; };
template <class> using Drop = int *;
template <class T> struct Hard {
  static_assert(sizeof(T) == 0);
  using type = R<1>;
  static constexpr bool value = true;
};
struct Explicit { explicit operator int *() const; };
extern double d;

template <class... P> typename Hard<List<P...>>::type box(List<P...>, typename Box<P>::type *...);
R<2> box(...);
static_assert(sizeof(box(List<E<1>>(), nullptr, nullptr)) == 2);
static_assert(sizeof(box(List<E<2>>(), &d, &d)) == 2);
static_assert(sizeof(box(List<E<3>, int>(), nullptr)) == 2);
static_assert(sizeof(box(List<E<4>>())) == 2);
static_assert(sizeof(box(List<>(), nullptr)) == 2);

// The arguments deduce every element, and another length than the list.
template <class... P> typename Hard<List<P...>>::type direct(List<P...>, P *...);
R<2> direct(...);
extern E<27> *e27;
extern E<28> *e28;
extern int *ip;
static_assert(sizeof(direct(List<E<27>>(), e27, ip)) == 2);
static_assert(sizeof(direct(List<E<28>, int>(), e28)) == 2);
static_assert(sizeof(direct(List<E<29>>())) == 2);

template <class... P> typename Hard<List<P...>>::type only(typename Box<P>::type *...);
template <class...> R<2> only(...);
static_assert(sizeof(only(nullptr)) == 2);

template <class... P, class... Q>
typename Hard<List<P...>>::type two(List<P...>, List<Q...>, typename Two<P, Q>::type *...);
R<2> two(...);
static_assert(sizeof(two(List<E<8>, char>(), List<long>(), nullptr, 0)) == 2);
static_assert(sizeof(two(List<E<9>>(), List<long>(), nullptr, 0)) == 2);

template <class... P> typename Hard<List<P...>>::type drop(List<P...>, Drop<P>...);
R<2> drop(...);
static_assert(sizeof(drop(List<E<10>>(), &d)) == 2);
static_assert(sizeof(drop(List<E<11>>(), 1)) == 2);
static_assert(sizeof(drop(List<E<12>>(), Explicit())) == 2);
static_assert(sizeof(drop(List<E<13>, int>(), 1, nullptr)) == 2);
static_assert(sizeof(drop(List<E<14>, int>(), nullptr, 1)) == 2);
static_assert(sizeof(drop(List<E<15>>(), nullptr, nullptr)) == 2);
static_assert(sizeof(drop(List<E<16>>(), nullptr, 1)) == 2);
static_assert(sizeof(drop(List<E<17>>())) == 2);

template <class... P> typename Hard<List<P...>>::type dronly(int, Drop<P>...);
R<2> dronly(...);
static_assert(sizeof(dronly(1, nullptr)) == 2);

// Also for the elements of an explicitly given pack if the pattern names
// another pack too.
template <class, class> using Drop2 = int *;
template <class... P, class... Q> typename Hard<List<Q...>>::type both(List<Q...>, Drop2<P, Q>...);
template <class...> R<2> both(...);
static_assert(sizeof(both<int>(List<E<31>>(), 1)) == 2);
static_assert(sizeof(both<int, int>(List<E<32>, int>(), 1, nullptr)) == 2);
static_assert(sizeof(both<int, int>(List<E<33>, int>(), nullptr, 1)) == 2);
static_assert(sizeof(both<int>(List<E<34>, int>(), 1, nullptr)) == 2);

// The second argument deduces nothing, the first another type than the list.
template <class... P> typename Hard<List<P...>>::type hole(List<P...>, P *...);
template <class L> R<2> hole(L, const int *, int *);
static_assert(sizeof(hole(List<E<35>, long>(), ip, {})) == 2);

// Nor are the associated constraints checked.
template <class... P>
  requires(Hard<List<P...>>::value)
R<1> constrained(List<P...>, Drop<P>...);
R<2> constrained(...);
static_assert(sizeof(constrained(List<E<19>>(), 1)) == 2);
static_assert(sizeof(constrained(List<E<20>>(), nullptr, nullptr)) == 2);
// The list deduces the explicitly given pack again: nothing extends it.
template <class... P>
  requires(Hard<List<P...>>::value)
R<1> again(List<P...>, typename Box<P>::type *...);
template <class...> R<2> again(...);
static_assert(sizeof(again<E<36>>(List<E<36>>(), nullptr, nullptr)) == 2);

// Non-type and template template packs.
template <int...> struct Ints {};
template <int... N> typename Hard<Ints<N...>>::type arr(Ints<N...>, int (*...p)[N + 1]);
R<2> arr(...);
static_assert(sizeof(arr(Ints<21>(), nullptr, nullptr)) == 2);
static_assert(sizeof(arr(Ints<22, 2>(), nullptr)) == 2);
template <template <class> class...> struct Tmpls {};
template <template <class> class... C>
typename Hard<Tmpls<C...>>::type tmpl(Tmpls<C...>, typename C<int>::type *...);
R<2> tmpl(...);
static_assert(sizeof(tmpl(Tmpls<Box>(), nullptr, nullptr)) == 2);
static_assert(sizeof(tmpl(Tmpls<Box, Box>(), nullptr)) == 2);

// A member template of a class template.
template <class T> struct Outer {
  template <class... P> static typename Hard<List<P...>>::type f(List<P...>, typename Two<T, P>::type *...);
  static R<2> f(...);
};
static_assert(sizeof(Outer<int>::f(List<E<25>>(), nullptr, nullptr)) == 2);
static_assert(sizeof(Outer<int>::f(List<E<26>, int>(), nullptr)) == 2);
