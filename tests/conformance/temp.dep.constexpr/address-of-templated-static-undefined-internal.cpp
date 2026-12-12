// [temp.dep.constexpr]/5, [basic.link]: each specialization below names its
// own templated object by address (through an alias template, a template
// template parameter, a placeholder parameter), so `get` is declared for a
// specialization whose argument has linkage and needs no definition here.
// Kiln named the template definition's object instead and warned that
// `get` "has internal linkage but is not defined" (-Wundefined-internal).
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
namespace alias {
template <int &> struct R { static int *get(); };
template <int &r> using AR = R<r>;
template <const int &> struct RC { static const int *get(); };
template <const int &r> using AC = RC<r>;
template <class T> int *f1() { static int s; return AR<s>::get(); }
template <class T> const int *f2() { static const int cs = 1; return AC<cs>::get(); }
template <class T> struct C {
  static int m;
  static const int cm;
  static int *a() { return AR<m>::get(); }
  static const int *b() { return AC<cm>::get(); }
};
template <class T> int C<T>::m;
template <class T> const int C<T>::cm = 2;
void use() { f1<int>(); f1<long>(); f2<int>(); f2<long>(); C<int>::a(); C<long>::b(); }
} // namespace alias
namespace ttp {
template <int &> struct R { static int *get(); };
template <const int &> struct RC { static const int *get(); };
template <template <int &> class TT> int *f() { static int s; return TT<s>::get(); }
template <template <const int &> class TT> struct W {
  template <class T> static const int *f() { static const int cs = 1; return TT<cs>::get(); }
};
void use() { f<R>(); W<RC>::f<int>(); }
} // namespace ttp
namespace placeholder {
template <auto> struct AV { static void *get(); };
template <decltype(auto)> struct DA { static void *get(); };
template <class T> void *f1() { static int arr[2]; return AV<arr>::get(); }
template <class T> void *f3() { static int arr[2]; return DA<arr>::get(); }
template <class T> struct C {
  static int arr[2];
  static void sf();
  static void *a() { return AV<arr>::get(); }
  static void *b() { return AV<sf>::get(); }
};
template <class T> int C<T>::arr[2];
void use() { f1<int>(); f1<long>(); f3<int>(); f3<long>(); C<int>::a(); C<long>::b(); }
} // namespace placeholder
