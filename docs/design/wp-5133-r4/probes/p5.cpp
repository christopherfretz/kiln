template<int*> struct X {};
template<void(*)()> struct Y {};
template<class T> struct C {
  static int sm; static void sf();
  int g() { X<&sm> x; Y<&sf> y; (void)x; (void)y; return 0; }
  template<class U> int h() { X<&sm> x; Y<&sf> y; (void)x; (void)y; return 0; }
};
template<class T> int C<T>::sm;
template<class T> void C<T>::sf() {}
int u = C<int>().g() + C<long>().h<char>();
struct B { static int bs; static void bf(); };
template<class T> struct D : B {
  using B::bs; using B::bf;
  int g() { X<&bs> x; Y<&bf> y; (void)x; (void)y; return 0; }
};
int u2 = D<int>().g();
namespace N { int nv; void nf(); }
template<class T> int k() { using N::nv; using N::nf; X<&nv> x; Y<&nf> y; (void)x; (void)y; return 0; }
int u3 = k<int>();
template<class T> int vt;
template<class T> void ft() {}
template<class T> int k2() { X<&vt<int>> x; Y<&ft<int>> y; (void)x; (void)y; return 0; }
int u4 = k2<long>();
template<class T> struct E { static int es; static void ef() {} };
template<class T> int E<T>::es;
template<class T> int k3() { X<&E<int>::es> x; Y<&E<int>::ef> y; (void)x; (void)y; return 0; }
int u5 = k3<long>();
