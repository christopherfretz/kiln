// [basic.link]/4, /14 (WP-3899): specializations (explicit, partial, and
// implicit instantiations) of function, class, and variable templates whose
// template arguments name a TU-local entity (unnamed-namespace type, compound
// type, nested specialization, pack element, unnamed-namespace template
// template argument, unnamed-namespace/static/block-scope lambda closure,
// pointer/class NTTP naming a static object) have internal linkage in LLVM IR,
// while external-argument controls keep external / linkonce_odr linkage.
// Compared with clang's IR.
//@ expect: ir
//@ std: c++23
//@ args: -stdlib=libc++
namespace {
struct X {};
template <class T> struct TT {};
auto anon_lam = []() {};
struct NS {
  static inline auto nl = [] { return 4; };
};
} // namespace
static int static_obj = 7;
struct Ext {};
template <class T> struct ExtTT {};
int ext_obj = 8;

struct SM {
  static inline auto ml = [] { return 1; };
  static constexpr auto cl = [] { return 2; };
};
template <class T> struct MC {
  template <class U> static int mt(U) { return 1; }
};
template <class T> struct MTS {
  static inline auto tl = [] { return 3; };
};
template <class T> struct Outer {
  template <class U> static inline int vt = 3;
};

template <class T> static int vt8 = 1;
template <> int vt8<char> = 2;
template <class T> static int vt8c = 1;
template <> int vt8c<X> = 2;
template <class T> static int vt8d = 1;

namespace legacy {
template <class T> int f(T) { return 0; }
template <> int f<X>(X) { return 1; }
template <> int f<Ext>(Ext) { return 2; }

template <class T> int g(T) { return 3; }

template <class T> struct C {
  static int sv;
  int m();
  virtual void v() {}
};
template <class T> int C<T>::sv = 1;
template <class T> int C<T>::m() { return 10; }

template <> struct C<X> {
  static int sv;
  int m();
  virtual void v() {}
};
int C<X>::sv = 2;
int C<X>::m() { return 20; }

template <> struct C<Ext> {
  static int sv;
  int m();
  virtual void v() {}
};
int C<Ext>::sv = 3;
int C<Ext>::m() { return 30; }

template <class T> struct P {
  int m() { return 1; }
};
template <class T> struct P<T *> {
  int m() { return 2; }
};

template <class T> int vt = 10;
template <> int vt<X> = 20;
template <> int vt<Ext> = 30;

template <class T> int vt_inst = 40;

template <class T> int vp = 1;
template <class T> int vp<T *> = 2;

template <class... Ts> int pack_f(Ts...) { return sizeof...(Ts); }
template <template <class> class T> int tt_f() { return 1; }
template <int *P> int nttp_f() { return *P; }
struct Holder {
  int *p;
};
template <Holder H> int class_nttp_f() { return *H.p; }
template <class T> struct TS {
  T t;
};
} // namespace legacy

int use() {
  using namespace legacy;
  C<X> cx;
  C<Ext> ce;
  C<X *> cxp;
  C<Ext *> cep;
  P<X *> pxp;
  P<Ext *> pep;
  return f(X{}) + f(Ext{}) + g(X{}) + g(Ext{}) + cx.m() + C<X>::sv + ce.m() + C<Ext>::sv +
         cxp.m() + C<X *>::sv + cep.m() + C<Ext *>::sv + pxp.m() + pep.m() + vt<X> + vt<Ext> +
         vt_inst<X> + vt_inst<Ext> + vp<X *> + vp<Ext *> + g(static_cast<X *>(nullptr)) +
         g(TS<X>{}) + pack_f(1, X{}) + pack_f(1, Ext{}) + tt_f<TT>() + tt_f<ExtTT>() +
         g(anon_lam) + nttp_f<&static_obj>() + nttp_f<&ext_obj>() +
         class_nttp_f<Holder{&static_obj}>() + class_nttp_f<Holder{&ext_obj}>() +
         MC<decltype(SM::ml)>::mt(1) + MC<decltype(SM::cl)>::mt(1) +
         MC<decltype(MTS<int>::tl)>::mt(1) + MC<decltype(NS::nl)>::mt(1) +
         Outer<decltype(SM::ml)>::vt<int> + Outer<decltype(NS::nl)>::vt<int> + g(SM::ml) +
         g(NS::nl) + vt8<char> + vt8c<X> + vt8d<int>;
}
