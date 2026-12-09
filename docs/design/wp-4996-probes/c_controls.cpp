#include "common.h"
// controls that must stay complete
template <class T> struct remove_ref { using type = T; };
template <class T> struct remove_ref<T &> { using type = T; };
template <class T> struct remove_cv { using type = T; };
template <class T> struct remove_cv<const T> { using type = T; };
template <class T> using decay_t = typename remove_cv<typename remove_ref<T>::type>::type;
struct OS {}; struct SV {};
template <class T, class E = void> struct provider {};
template <> struct provider<int> { static void format(const int &, OS &, SV); };
template <class P> struct provider<P *> { static void format(P *const &, OS &, SV); static void format(int); };
template <class T> struct has {
  using Decayed = decay_t<T>;
  typedef void (*Sig)(const Decayed &, OS &, SV);
  template <class U> static char test(SameDecl<Sig, &U::format> *);
  template <class U> static double test(...);
  static bool const value = (sizeof(test<provider<Decayed>>(nullptr)) == 1); };
template <class T> struct u : IC<bool, has<T>::value> {};
static_assert(u<const int &>::value); static_assert(u<char *const &>::value); static_assert(!u<long>::value);
// libstdc++-shaped declval
template <class T, class U = T &&> U declval_(int);
template <class T> T declval_(long);
template <class T> auto dv() noexcept -> decltype(declval_<T>(0));
struct Fn { unsigned long operator()(int) const noexcept; };
struct Fl { unsigned long operator()(long) const; };
template <class F, class... A> constexpr bool nt(Tag) { return noexcept(dv<F>()(dv<A>()...)); }
template <class F, class... A> struct cn : IC<bool, nt<F, A...>(Tag{})> {};
static_assert(cn<const Fn &, const int &>::value); static_assert(!cn<const Fl &, const long &>::value);
