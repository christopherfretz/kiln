struct Z { char c[2]; };
template <bool B> struct V { static constexpr bool v = B; };
template <class O> struct S {
  static constexpr bool v = true;
  using t = O;
  using n = S<O *>;
  struct M { static constexpr bool k = true; char c[3]; };
  enum E { e1 };
};
template <class O> struct Base : S<O> {};
struct P { using x = S<long>; };
#define ALIAS(name, ...) template <class T> using name = V<requires { requires sizeof(T) == 1; __VA_ARGS__ }>
template <class O> struct X {
  struct L { static constexpr bool k = true; char c[5]; struct D { static constexpr bool k = true; char c[7]; }; };
  static S<O[2]> f;
  ALIAS(Member, requires O::v;);
  ALIAS(Typedef, requires sizeof(typename O::t) == 4;);
  ALIAS(Size, requires sizeof(O) == 1;);
  ALIAS(Nested, requires O::M::k;);
  ALIAS(NestedSize, requires sizeof(typename O::M) == 3;);
  ALIAS(Enumerator, requires O::e1 == 0;);
  ALIAS(OwnSize, requires sizeof(L) == 5;);
  ALIAS(Own, requires L::k;);
  ALIAS(Object, requires sizeof(f) == 1;);
  ALIAS(TypedefSize, requires sizeof(typename O::n) == 1;);
  ALIAS(Align, requires alignof(O) == 1;);
  ALIAS(InnerSize, requires sizeof(typename L::D) == 7;);
  ALIAS(Inner, requires L::D::k;);
  ALIAS(Other, requires S<O>::v;);
  ALIAS(OtherConst, requires S<const O>::v;);
};
template <class O> struct W {
  ALIAS(Size, requires sizeof(typename O::x) == 1;);
  ALIAS(Member, requires O::x::v;);
};
