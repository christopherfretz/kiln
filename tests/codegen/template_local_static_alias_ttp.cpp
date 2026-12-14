// [temp.dep.constexpr]/5, [temp.alias]/2: a template argument that binds a
// templated object or function with static storage duration by address
// stays dependent through an alias template's substitution (also an alias
// of an alias, an alias with a template template parameter), for a
// template template parameter (`TT<s>`, also bound to an alias template)
// and for a placeholder parameter given an array or function (`AV<arr>`
// with `template<auto>` or `template<decltype(auto)>`, after a type
// parameter, a variable template), so each specialization names its own
// object. Kiln shared the template definition's object for the alias and
// placeholder forms, and left `TT<s>` dependent in the instantiated body.
// Constants passed by value stay one value. Compared with clang 19 and 22
// (ir_vs_clang).
namespace alias {
template <int &> struct R { static int *get(); };
template <int &r> using AR = R<r>;
template <class T> int *f1() { static int s; return AR<s>::get(); }
template <class T> struct C { static int m; static int *a() { return AR<m>::get(); } };
template <class T> int C<T>::m;
template <const int &> struct RC { static const int *get(); };
template <const int &r> using AC = RC<r>;
template <class T> const int *f2() { static const int cs = 1; return AC<cs>::get(); }
template <class T> struct D { static const int m; static const int *a() { return AC<m>::get(); } };
template <class T> const int D<T>::m = 2;
template <int &r> using AAR = AR<r>;
template <class T> int *f3() { static int s; return AAR<s>::get(); }
template <template <int &> class TT, int &r> using ATT = TT<r>;
template <class T> int *f4() { static int s; return ATT<R, s>::get(); }
template <int> struct V { static int *get(); };
template <int n> using AV = V<n>;
template <class T> int *f5() { static constexpr int N = 3; return AV<N>::get(); }
void use() { f1<int>(); f1<long>(); C<int>::a(); C<long>::a(); f2<int>(); f2<long>(); D<int>::a(); D<long>::a();
  f3<int>(); f3<long>(); f4<int>(); f4<long>(); f5<int>(); f5<long>(); }
} // namespace alias
namespace ttp {
template <int &> struct R { static int *get(); };
template <template <int &> class TT> int *f() { static int s; return TT<s>::get(); }
template <const int &> struct RC { static const int *get(); };
template <template <const int &> class TT> struct W { template <class T> static const int *f() { static const int cs = 1; return TT<cs>::get(); } };
template <template <int &> class TT> struct X { static int m; static int *a() { return TT<m>::get(); } };
template <template <int &> class TT> int X<TT>::m;
template <template <int *> class TT> int *g() { static int s; return TT<&s>::get(); }
template <int *> struct P { static int *get(); };
template <int> struct V { static int *get(); };
template <template <int> class TT> int *h() { static constexpr int N = 3; return TT<N>::get(); }
int *use() { f<R>(); W<RC>::f<int>(); X<R>::a(); g<P>(); h<V>(); return nullptr; }
} // namespace ttp
namespace placeholder {
template <auto> struct AV { static void *get(); };
template <decltype(auto)> struct DA { static void *get(); };
template <class T> void *f1() { static int arr[2]; return AV<arr>::get(); }
template <class T> void *f3() { static int arr[2]; return DA<arr>::get(); }
template <class T> struct C { static int arr[2]; static void *a() { return AV<arr>::get(); } static void sf(); static void *b() { return AV<sf>::get(); } };
template <class T> int C<T>::arr[2];
template <class T> void tf() {}
template <class T> void *f4() { return AV<tf<T>>::get(); }
template <class U, auto v> struct UA { static void *get(); };
template <class T> void *f5() { static int arr[2]; return UA<int, arr>::get(); }
template <class T> void *f6() { static constexpr int N = 4; return AV<N>::get(); }
template <class T> void *f7() { static constexpr int N = 4; return DA<N>::get(); }
template <int &r> int *vt = &r;
template <class T> int *f8() { static int s; return vt<s>; }
template <auto v> void *va = (void*)v;
template <class T> void *f9() { static int arr[2]; return va<arr>; }
void *use() { f1<int>(); f1<long>(); f3<int>(); f3<long>(); C<int>::a(); C<long>::a(); C<int>::b(); C<long>::b();
  f4<int>(); f4<long>(); f5<int>(); f5<long>(); f6<int>(); f6<long>(); f7<int>(); f7<long>(); f8<int>(); f8<long>(); f9<int>(); return f9<long>(); }
} // namespace placeholder
namespace neighbours {
template <int &> struct R { static int *get(); };
template <int *> struct P { static int *get(); };
template <auto> struct AV { static void *get(); };
template <class T> struct id { using type = T; };
template <auto v> using AA = AV<v>;
template <int *p> using AP = P<p>;
template <class U, typename id<U>::type v> using AI = R<v>;
template <int &r> using AR = R<r>;
template <class T> void *n1() { static int arr[2]; return AA<arr>::get(); }
template <class T> int *n2() { static int arr[2]; return AP<arr>::get(); }
template <class T> int *n3() { static int s; return AI<int &, s>::get(); }
template <template <int &> class TT> int *n4() { static int s; return TT<s>::get(); }
template <template <auto> class TT> void *n5() { static int arr[2]; return TT<arr>::get(); }
template <template <int *> class TT> int *n6() { static int arr[2]; return TT<arr>::get(); }
template <template <class U, U> class TT> int *n7() { static int s; return TT<int &, s>::get(); }
template <class U, U> struct RU { static int *get(); };
template <auto v> using AAA = AA<v>;
template <class T> void *n8() { static int arr[2]; return AAA<arr>::get(); }
template <const int &r> const int *vr = &r;
template <class T> struct C { static const int m; static const int *a() { return vr<m>; } };
template <class T> const int C<T>::m = 1;
template <int n> struct V { static int *get(); };
template <int n> using AVv = V<n>;
template <template <int> class TT> int *n9() { static constexpr int N = 5; return TT<N>::get(); }
template <class T> int *n10() { static constexpr int N = 5; return AVv<N>::get(); }
template <class T> void *n11() { static constexpr int N = 5; return AA<N>::get(); }
void *use() { n1<int>(); n1<long>(); n2<int>(); n2<long>(); n3<int>(); n3<long>(); n4<AR>(); n4<R>();
  n5<AV>(); n6<P>(); n7<RU>(); n8<int>(); n8<long>(); C<int>::a(); C<long>::a(); n9<V>(); n10<int>(); n10<long>(); n11<int>(); return n11<long>(); }
} // namespace neighbours
namespace alias_addr {
template <int *> struct X { static int *get(); };
template <int &r> using AX = X<&r>;
template <int &r> using AY = X<(&r)>;
template <class T> int *f1() { static int s; return AX<s>::get(); }
template <class T> int *f2() { static int s; return AY<s>::get(); }
void use() { f1<int>(); f1<long>(); f2<int>(); f2<long>(); }
} // namespace alias_addr
