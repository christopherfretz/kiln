// [dcl.type.class.deduct]/2, [temp.res.general]/4: `typename M<O>::G` is a
// placeholder for a deduced class type in a functional cast and in the
// declaration of any variable, too, when substitution finds a class template
// or an alias template of one. Each function returns 7 when the deduced type
// is `M<Y>::G<Z>`.
//@ std: c++20
//@ expect: run
struct Y { int v = 1; };
struct Z { int v = 2; };
template <class O> struct M {
  template <class T> struct G {
    T t;
    O o;
    constexpr G(T a, O b) : t(a), o(b) {}
    constexpr G(T a) : t(a), o() {}
  };
  template <class T> using A = G<T>;
};
struct None {};
template <> struct M<None> {};
template <class X> struct Seven { static constexpr int v = 0; };
template <> struct Seven<M<Y>::G<Z>> { static constexpr int v = 7; };
#define SEVEN(...) Seven<__remove_cv(decltype(__VA_ARGS__))>::v

#define CASES(ns, G)                                                           \
  namespace ns {                                                               \
  template <class O, class T> int paren() { auto x = typename M<O>::G(T{}, O{}); return SEVEN(x); } \
  template <class O, class T> int one() { auto x = typename M<O>::G(T{}); return SEVEN(x); } \
  template <class O, class T> int brace() { auto x = typename M<O>::G{T{}, O{}}; return SEVEN(x); } \
  template <class O, class T> int copy() { typename M<O>::G y(T{}, O{}); auto x = typename M<O>::G(y); return SEVEN(x); } \
  template <class O, class T> int capture() { return [y = typename M<O>::G(T{}, O{})] { return SEVEN(y); }(); } \
  template <class O, class T> int constant() { static_assert(typename M<O>::G(T{}, O{}).t.v == 2); return 7; } \
  template <class O, class T, class X = decltype(typename M<O>::G(T{}, O{}))> int argument() { return Seven<X>::v; } \
  template <class O, class T> auto trailing() -> decltype(typename M<O>::G(T{}, O{})) { return {T{}, O{}}; } \
  template <class O, class T> concept Forms = requires { typename M<O>::G(T{}, O{}); }; \
  template <class O, class T> int variable() { typename M<O>::G x(T{}, O{}); return SEVEN(x); } \
  template <class O, class T> int variable_list() { const typename M<O>::G x = {T{}, O{}}; return SEVEN(x); } \
  template <class O, class T> int condition() { if (typename M<O>::G x{T{}, O{}}; x.t.v == 2) return SEVEN(x); return 0; } \
  template <class O, class T> int loop() { T a[1]; for (typename M<O>::G x : a) return SEVEN(x); return 0; } \
  template <class O, class T> struct Members {                                 \
    static inline typename M<O>::G x{T{}, O{}};                                \
    static constexpr typename M<O>::G c{T{}, O{}};                             \
    static int inside() { return x.t.v == 2 && c.t.v == 2 ? SEVEN(x) : 0; }    \
  };                                                                           \
  template <class O> struct MemberTemplate {                                   \
    template <class T> static constexpr typename M<O>::G x{T{}, O{}};          \
  };                                                                           \
  template <class O, class T> auto pick(int) -> decltype(typename M<O>::G(T{}, O{}), 1) { return 1; } \
  template <class O, class T> int pick(long) { return 2; }                     \
  int all() {                                                                  \
    if (paren<Y, Z>() != 7) return 1;                                          \
    if (one<Y, Z>() != 7) return 2;                                            \
    if (brace<Y, Z>() != 7) return 3;                                          \
    if (copy<Y, Z>() != 7) return 4;                                           \
    if (capture<Y, Z>() != 7) return 5;                                        \
    if (constant<Y, Z>() != 7) return 9;                                       \
    if (argument<Y, Z>() != 7) return 10;                                      \
    if (SEVEN(trailing<Y, Z>()) != 7) return 11;                               \
    if (!Forms<Y, Z> || Forms<None, Z>) return 12;                             \
    if (variable<Y, Z>() != 7) return 13;                                      \
    if (variable_list<Y, Z>() != 7) return 14;                                 \
    if (condition<Y, Z>() != 7) return 15;                                     \
    if (loop<Y, Z>() != 7) return 16;                                          \
    if (SEVEN(Members<Y, Z>::x) != 7 || Members<Y, Z>::inside() != 7) return 17; \
    if (MemberTemplate<Y>::template x<Z>.t.v != 2) return 18;                  \
    if (pick<Y, Z>(0) != 1 || pick<None, Z>(0) != 2) return 19;                \
    return 0;                                                                  \
  }                                                                            \
  }
CASES(class_template, G)
CASES(alias_template, A)

int main() {
  if (int r = class_template::all()) return r;
  if (int r = alias_template::all()) return 30 + r;
}
