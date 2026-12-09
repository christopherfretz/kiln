// [expr.prim.lambda.closure], [temp.alias] (WP-4861): lambdas inside alias
// templates declared in `extern "C++" { ... }` vs translation-unit and nested
// namespace scopes produce distinct closure types and return the expected
// values across inline functions, templates, variables, and class templates.
//@ std: c++23
//@ expect: run
//@ stdout: 59 67 31 49 23 8
extern "C" int printf(const char *, ...);

template <auto F> struct Box {
  static int get() { return F(); }
};

template <class T> using PlainL = decltype([] { return 1; });
template <class T> using PlainB = Box<[] { return 11; }>;
extern "C++" {
template <class T> using LinkL = decltype([] { return 2; });
template <class T> using LinkB = Box<[] { return 12; }>;
namespace LN {
template <class T> using LNL = decltype([] { return 3; });
}
}
namespace N {
extern "C++" {
template <class T> using NLinkL = decltype([] { return 5; });
template <class T> using NLinkB = Box<[] { return 15; }>;
}
}

template <class T> int use_type(T t) { return t(); }

inline int inl_fn() {
  return use_type(PlainL<int>{}) + use_type(LinkL<int>{}) +
         use_type(LN::LNL<int>{}) + use_type(N::NLinkL<int>{}) +
         use_type([] { return 10; }) + PlainB<int>::get() + LinkB<int>::get() +
         N::NLinkB<int>::get();
}

int plain_fn() {
  return inl_fn() + use_type(PlainL<long>{}) + use_type(LinkL<long>{}) +
         use_type(N::NLinkL<long>{});
}

template <class U> int tmpl_fn() {
  return use_type(PlainL<U>{}) + use_type(LinkL<U>{}) +
         use_type(LN::LNL<U>{}) + use_type(N::NLinkL<U>{}) +
         use_type([] { return 20; });
}

inline auto v_plain = PlainL<char>{};
inline auto v_link = LinkL<char>{};
inline auto v_ln = LN::LNL<char>{};
inline auto v_nlink = N::NLinkL<char>{};
inline auto vb_plain = PlainB<char>{};
inline auto vb_link = LinkB<char>{};
inline auto vb_nlink = N::NLinkB<char>{};

int call_vars() {
  return v_plain() + v_link() + v_ln() + v_nlink() + vb_plain.get() +
         vb_link.get() + vb_nlink.get();
}

template <class T> inline auto vt_plain = PlainB<T>{};
template <class T> inline auto vt_link = LinkB<T>{};
int use_vt() { return vt_plain<int>.get() + vt_link<int>.get(); }

template <class U> struct TS {
  PlainL<U> m1;
  LinkL<U> m2;
  N::NLinkL<U> m3;
};
int use_ts(TS<int> s) { return s.m1() + s.m2() + s.m3(); }

int main() {
  int a = inl_fn();
  int b = plain_fn();
  int c = tmpl_fn<short>();
  int d = call_vars();
  int e = use_vt();
  int f = use_ts(TS<int>{});
  printf("%d %d %d %d %d %d\n", a, b, c, d, e, f);
  return (a == 59 && b == 67 && c == 31 && d == 49 && e == 23 && f == 8) ? 0 : 1;
}
