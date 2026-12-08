// [expr.prim.lambda.closure], [temp.alias] (WP-4861): an alias template
// directly inside `extern "C++" { ... }` enters its own `LinkageSpec` context
// rather than the use site (matching clang's `CheckTemplateIdType`, where
// `isFileContext()` is `TranslationUnit | Namespace` only). Inside an inline
// function, its closure does not consume a slot in the function's numbering
// stream; inside a non-alias template instantiation, it numbers in the
// enclosing semantic TU or namespace stream with matching linkage; and
// NTTP lambdas inside inline variables / variable templates keep the variable
// as their mangling context.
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
namespace NSCol {
template <class T = decltype([] { return 1; })> struct A {
  int f() { return T{}(); }
};
extern "C++" {
template <class T> using LA = decltype([] { return 2; });
}
}
template <class U> int use_nscol() { return NSCol::A<>{}.f() * 10 + NSCol::LA<U>{}(); }
template int use_nscol<int>();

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
template int tmpl_fn<short>();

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
