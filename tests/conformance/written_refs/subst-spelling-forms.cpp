//@ std: c++20
//@ args: -fkiln-dump-written-ref-spellings
//@ written-refs: subst-spelling-forms.refs

// Spelling records of substitution keys (WP-5118, spec/ast.md §18.14.13):
// written and formed arguments, defaults formed during the conversion, a
// decltype argument as written, an alias of an alias, a pack, a concept-id's
// satisfaction and a class template default (subst-spelling-paths.cpp: more).
template<class T> T &&declval();
template<class T> struct Id { using type = T; };
template<class T> using id_t = typename Id<T>::type;
template<class T> using id2_t = id_t<T>;
template<class T, class U = id_t<T *>> struct Pair { T *a; U b; };
template<class T, class U = decltype(declval<T>() + 1)> using sum_t = Id<U>;
template<class... Ts> using first_t = typename Id<void (*)(Ts...)>::type;
template<class T, auto N = sizeof(T)> struct Sized { static constexpr auto value = N; };
template<class T> concept Small = sizeof(T) < 8;
template<Small T> using small_t = id2_t<T>;
template<class T> auto twice(T t) -> decltype(t + t) { return t + t; }

using A = id2_t<int>;
using B = sum_t<char>;
using C = sum_t<int, decltype(declval<long>())>;
using D = first_t<int, id_t<char>>;
using E = small_t<short>;
Pair<int> p;
constexpr auto s = Sized<double>::value;
template<class T> struct Use {
  using X = id2_t<T>;
  using Y = sum_t<T>;
  Pair<T> q;
};
Use<long> u;
int t = twice(1);
