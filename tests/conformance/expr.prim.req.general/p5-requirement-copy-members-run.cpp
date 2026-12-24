// [temp.over.link]/5: a requirement that names a member of the enclosing
// class template (a static data member, a function, a member class, an
// enumerator, a typedef, a name of a using-declaration, a member of a base)
// names the one of `M<Y>` in `M<Y>::A<T>` and the one of `M<Z>` in
// `M<Z>::A<T>`: two types, two functions, and two symbols, those of clang 22
// (crates/kiln_codegen/tests/mangle_vs_clang.rs compares them). With one
// symbol the program returns 1 for both calls.
//@ std: c++20
//@ expect: run
//@ requires: clang>=22
struct Y { char c[1]; static constexpr int w = 1; };
struct Z { char c[2]; static constexpr int w = 2; };
template <bool B> struct V { static constexpr bool v = B; };
template <class T> struct Base {
  using t = T;
  static constexpr int s = sizeof(T);
  static constexpr int f() { return sizeof(T); }
};
#define ALIAS(...) template <class T> using A = V<requires { requires sizeof(T) == 2; __VA_ARGS__ }>

template <class O> struct Var { static constexpr int s = sizeof(O); ALIAS(requires s == 1;); };
template <class O> struct Own { static constexpr int s = sizeof(O); ALIAS(requires Own::s == 1;); };
template <class O> struct Later { static const int s; ALIAS(requires s == 1;); };
template <class O> const int Later<O>::s = sizeof(O);
template <class O> struct Fun { static constexpr int f() { return sizeof(O); } ALIAS(requires f() == 1;); };
template <class O> struct FunP { static constexpr bool f(O *) { return sizeof(O) == 1; } ALIAS(requires f((O *)nullptr);); };
template <class O> struct Fld { O o; ALIAS(requires sizeof(o) == 1;); };
template <class O> struct Cls { struct L { O o; }; ALIAS(requires sizeof(L) == 1;); };
template <class O> struct ClsLater { struct L; ALIAS(requires sizeof(L) == 1;); };
template <class O> struct ClsLater<O>::L { O o; };
template <class O> struct ClsVar { struct L { static constexpr int s = sizeof(O); }; ALIAS(requires L::s == 1;); };
template <class O> struct ClsPtr { struct L { O o; }; static constexpr bool f(L *) { return sizeof(O) == 1; } ALIAS(requires f((L *)nullptr);); };
template <class O> struct Enu { enum E { e = sizeof(O) }; ALIAS(requires e == 1;); };
template <class O> struct EnuC { enum class E { e = sizeof(O) }; ALIAS(requires (int)E::e == 1;); };
template <class O> struct Tdf { typedef O t; ALIAS(requires sizeof(t) == 1;); };
template <class O> struct UsV : O { using O::c; ALIAS(requires sizeof(c) == 1;); };
template <class O> struct UsS : Base<O> { using Base<O>::s; ALIAS(requires s == 1;); };
template <class O> struct UsF : Base<O> { using Base<O>::f; ALIAS(requires f() == 1;); };
template <class O> struct UsT : Base<O> { using typename Base<O>::t; ALIAS(requires sizeof(t) == 1;); };
template <class O> struct Bas : Base<O> { ALIAS(requires Bas::s == 1;); };
template <class O> struct Part;
template <class O> struct Part<O *> { static constexpr int s = sizeof(O); ALIAS(requires s == 1;); };
template <class O> struct PartE;
template <class O> struct PartE<O *> { enum { e = sizeof(O) }; ALIAS(requires e == 1;); };
template <class O> struct Out { template <class P> struct In { static constexpr int s = sizeof(O); ALIAS(requires s == 1;); }; };
template <class O> struct Up { static constexpr int s = sizeof(O); template <class P> struct In { ALIAS(requires s == 1;); }; };
template <class P> struct Low { template <class O> struct In { static constexpr int s = sizeof(O); ALIAS(requires s == 1;); }; };
template <class O> struct Mem { struct In { static constexpr int s = sizeof(O); ALIAS(requires s == 1;); }; };
template <class O> struct Nst { struct L { struct D { static constexpr int s = sizeof(O); }; }; ALIAS(requires L::D::s == 1;); };
template <class O> struct NstE { struct L { enum class E { e = sizeof(O) }; }; ALIAS(requires (int)L::E::e == 1;); };
template <class O> struct NstT { struct L { struct D { O o; }; }; ALIAS(requires sizeof(typename L::D) == 1;); };
template <class O> struct NstB { struct L { enum class E { e = sizeof(O) }; }; struct B : L {}; ALIAS(requires (int)B::E::e == 1;); };
template <class O> struct OwnE { enum class E { e = sizeof(O) }; ALIAS(requires (int)OwnE::E::e == 1;); };
template <class O> struct EnuQ { enum E { e = sizeof(O) }; ALIAS(requires E::e == 1;); };
template <class O> struct Cst { static constexpr int s = sizeof(O); ALIAS(requires s == 1; requires Cst<const O>::s == 1;); };

#define FORMS(X) X(Var, Var<Y>, Var<Z>) X(Own, Own<Y>, Own<Z>) X(Later, Later<Y>, Later<Z>) X(Fun, Fun<Y>, Fun<Z>) \
  X(FunP, FunP<Y>, FunP<Z>) X(Fld, Fld<Y>, Fld<Z>) X(Cls, Cls<Y>, Cls<Z>) X(ClsLater, ClsLater<Y>, ClsLater<Z>) \
  X(ClsVar, ClsVar<Y>, ClsVar<Z>) X(ClsPtr, ClsPtr<Y>, ClsPtr<Z>) X(Enu, Enu<Y>, Enu<Z>) X(EnuC, EnuC<Y>, EnuC<Z>) \
  X(Tdf, Tdf<Y>, Tdf<Z>) X(UsV, UsV<Y>, UsV<Z>) X(UsS, UsS<Y>, UsS<Z>) X(UsF, UsF<Y>, UsF<Z>) X(UsT, UsT<Y>, UsT<Z>) \
  X(Bas, Bas<Y>, Bas<Z>) X(Part, Part<Y *>, Part<Z *>) X(PartE, PartE<Y *>, PartE<Z *>) X(Out, Out<Y>::In<int>, Out<Z>::In<int>) \
  X(Up, Up<Y>::In<int>, Up<Z>::In<int>) X(Low, Low<int>::In<Y>, Low<int>::In<Z>) X(Mem, Mem<Y>::In, Mem<Z>::In) \
  X(Nst, Nst<Y>, Nst<Z>) X(NstE, NstE<Y>, NstE<Z>) X(NstT, NstT<Y>, NstT<Z>) X(NstB, NstB<Y>, NstB<Z>) \
  X(OwnE, OwnE<Y>, OwnE<Z>) X(EnuQ, EnuQ<Y>, EnuQ<Z>) X(Cst, Cst<Y>, Cst<Z>)

#define DEF(n, a, b) \
  template <class T> int h##n(typename a::template A<T> *) { return 1; } \
  template <class T> int h##n(typename b::template A<T> *) { return 2; }
FORMS(DEF)
int main() {
  V<true> t;
  V<false> f;
  int n = 0;
#define CHECK(name, a, b) ++n; if (h##name<Z>(&t) * 10 + h##name<Z>(&f) != 12) return n;
  FORMS(CHECK)
}
