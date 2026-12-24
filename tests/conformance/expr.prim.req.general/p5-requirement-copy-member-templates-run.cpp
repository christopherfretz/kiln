// [temp.over.link]/5: as `p5-requirement-copy-members-run.cpp`, where a
// requirement names a member template of the enclosing class template, or
// has a lambda. clang 22 gives both functions one name for `N<T>::v` and
// `w<T>` ("definition with same mangled name"), and takes the two over
// `f<T>()` for one ("redefinition").
//@ std: c++20
//@ expect: run
//@ skip(clang): clang 22 rejects the member templates
struct Y { char c[1]; };
struct Z { char c[2]; };
template <bool B> struct V { static constexpr bool v = B; };
#define ALIAS(...) template <class T> using A = V<requires { requires sizeof(T) == 2; __VA_ARGS__ }>
template <class X> constexpr int size = sizeof(X);
template <template <class> class X> constexpr int size_of = sizeof(X<int>);

template <class O> struct Cls { template <class U> struct N { static constexpr int v = sizeof(O); }; ALIAS(requires N<T>::v == 1;); };
template <class O> struct ClsI { template <class U> struct N { static constexpr int v = sizeof(O); }; ALIAS(requires N<int>::v == 1;); };
template <class O> struct Fun { template <class U> static constexpr int f() { return sizeof(O); } ALIAS(requires f<T>() == 1;); };
template <class O> struct Var { template <class U> static constexpr int w = sizeof(O); ALIAS(requires w<T> == 1;); };
template <class O> struct VarI { template <class U> static constexpr int w = sizeof(O); ALIAS(requires w<int> == 1;); };
template <class O> struct Arg { struct L { O o; }; ALIAS(requires size<L> == 1;); };
template <class O> struct Ttp { template <class U> struct N { O o; }; ALIAS(requires size_of<N> == 1;); };
template <class O> struct Lam { ALIAS(requires [] { return sizeof(O) == 1; }();); };
template <class O> struct Lam2 { ALIAS(requires [] { return sizeof(O) == 3; }() || [] { return sizeof(O) == 1; }();); };
template <class O> struct Con { template <class T> static constexpr bool k = sizeof(O) == 1; ALIAS(requires k<T>;); };

#define FORMS(X) X(Cls) X(ClsI) X(Fun) X(Var) X(VarI) X(Arg) X(Ttp) X(Lam) X(Lam2) X(Con)
#define DEF(n) \
  template <class T> int h##n(typename n<Y>::template A<T> *) { return 1; } \
  template <class T> int h##n(typename n<Z>::template A<T> *) { return 2; }
FORMS(DEF)

int main() {
  V<true> t;
  V<false> f;
  int n = 0;
#define CHECK(name) ++n; if (h##name<Z>(&t) * 10 + h##name<Z>(&f) != 12) return n;
  FORMS(CHECK)
}
