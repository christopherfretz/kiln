// [temp.dep.general]/4 (WP-4773): unqualified lookup inside a template
// definition does not search dependent bases. When an unqualified name inside a
// nested class or member class template with a dependent base finds an
// enclosing class's dependent `using`-declaration (`UnresolvedUsingValue`),
// instantiation must look the name up in that enclosing class's specialization
// rather than re-searching the nested class's newly-concrete dependent base.
//@ expect: compile-ok
//@ strict-diags
//@ args: -std=c++20

template <class, int> struct P {};
template <class, class> struct PT {};
template <class A, class B> struct same {
  static constexpr bool v = false;
};
template <class A> struct same<A, A> {
  static constexpr bool v = true;
};

// 1. Enumerator (member alias, default arg, member function, member var template)
struct BaseEnum {
  enum { V = 6 };
};
struct OtherEnum {
  enum { V = 9 };
};
template <class T> struct OEnum : T {
  using T::V;
  template <class X> struct N : X {
    template <class U> using I = P<U, (int)V>;
    template <class U, int K = (int)V> struct D {
      static constexpr int val = K;
    };
    static constexpr int f() { return (int)V; }
    template <class U> static constexpr int vt = (int)V;
  };
};
static_assert(same<OEnum<BaseEnum>::N<OtherEnum>::I<int>, P<int, 6>>::v);
static_assert(OEnum<BaseEnum>::N<OtherEnum>::D<int>::val == 6);
static_assert(OEnum<BaseEnum>::N<OtherEnum>::f() == 6);
static_assert(OEnum<BaseEnum>::N<OtherEnum>::vt<int> == 6);

// 2. Static data member
struct BaseData {
  static constexpr int x = 6;
};
struct OtherData {
  static constexpr int x = 9;
};
template <class T> struct OData : T {
  using T::x;
  template <class X> struct N : X {
    template <class U> using I = P<U, x>;
    template <class U, int K = x> struct D {
      static constexpr int val = K;
    };
    static constexpr int f() { return x; }
  };
};
static_assert(same<OData<BaseData>::N<OtherData>::I<int>, P<int, 6>>::v);
static_assert(OData<BaseData>::N<OtherData>::D<int>::val == 6);
static_assert(OData<BaseData>::N<OtherData>::f() == 6);

// 3. Static member function (single, overloaded, dependent call, mixed with O's own overload)
struct BaseFn {
  static constexpr int fn() { return 6; }
  static constexpr int ov(int) { return 61; }
  static constexpr int ov(double) { return 62; }
};
struct OtherFn {
  static constexpr int fn() { return 9; }
  static constexpr int ov(int) { return 91; }
  static constexpr int ov(double) { return 92; }
};
template <class T> struct OFn : T {
  using T::fn;
  using T::ov;
  template <class X> struct N : X {
    template <class U> using I = P<U, fn()>;
    template <class U, int K = fn()> struct D {
      static constexpr int val = K;
    };
    template <class U> using IOv1 = P<U, ov(1)>;
    template <class U> using IOv2 = P<U, ov(1.0)>;
    template <class U> using IOvDep = P<U, ov(U{})>;
    template <class U, int K = ov(1)> struct DOv {
      static constexpr int val = K;
    };
    static constexpr int f() { return fn() + ov(1) + ov(1.0); }
    template <class U> static constexpr int call_ov(U u) { return ov(u); }
  };
};
static_assert(same<OFn<BaseFn>::N<OtherFn>::I<int>, P<int, 6>>::v);
static_assert(OFn<BaseFn>::N<OtherFn>::D<int>::val == 6);
static_assert(same<OFn<BaseFn>::N<OtherFn>::IOv1<int>, P<int, 61>>::v);
static_assert(same<OFn<BaseFn>::N<OtherFn>::IOv2<int>, P<int, 62>>::v);
static_assert(same<OFn<BaseFn>::N<OtherFn>::IOvDep<int>, P<int, 61>>::v);
static_assert(OFn<BaseFn>::N<OtherFn>::DOv<int>::val == 61);
static_assert(OFn<BaseFn>::N<OtherFn>::f() == 6 + 61 + 62);
static_assert(OFn<BaseFn>::N<OtherFn>::call_ov(1) == 61);
static_assert(OFn<BaseFn>::N<OtherFn>::call_ov(1.0) == 62);

template <class T> struct OFnMix : T {
  using T::ov;
  static constexpr int ov(char) { return 63; }
  template <class X> struct N : X {
    template <class U> using IOvI = P<U, ov(1)>;
    template <class U> using IOvC = P<U, ov('a')>;
  };
};
static_assert(same<OFnMix<BaseFn>::N<OtherFn>::IOvI<int>, P<int, 61>>::v);
static_assert(same<OFnMix<BaseFn>::N<OtherFn>::IOvC<int>, P<int, 63>>::v);

// 4. Member function template in O alongside dependent `using T::ft;`
struct BaseFT {
  template <class Z> static constexpr int ft(Z) { return 60; }
};
struct OtherFT {
  template <class Z> static constexpr int ft(Z) { return 90; }
};
template <class T> struct OFT : T {
  using T::ft;
  template <class Z> static constexpr int ft(Z, int) { return 61; }
  template <class X> struct N : X {
    template <class U> using I1 = P<U, ft<int>(1)>;
    template <class U> using I2 = P<U, ft<int>(1, 2)>;
  };
};
static_assert(same<OFT<BaseFT>::N<OtherFT>::I1<int>, P<int, 60>>::v);
static_assert(same<OFT<BaseFT>::N<OtherFT>::I2<int>, P<int, 61>>::v);

// 5. Member type / alias (`using typename T::Ty;`)
struct BaseTy {
  using Ty = int;
};
struct OtherTy {
  using Ty = long;
};
template <class T> struct OTy : T {
  using typename T::Ty;
  template <class X> struct N : X {
    template <class U> using I = PT<U, Ty>;
    template <class U, class K = Ty> struct D {
      using type = K;
    };
  };
};
static_assert(same<OTy<BaseTy>::N<OtherTy>::I<char>, PT<char, int>>::v);
static_assert(same<OTy<BaseTy>::N<OtherTy>::D<char>::type, int>::v);

// 6. Member templates (non-dependent using & concrete member templates in O)
struct BaseTmpl {
  template <class Z> struct Tmpl {
    static constexpr int v = 6;
  };
};
struct OtherTmpl {
  template <class Z> struct Tmpl {
    static constexpr int v = 9;
  };
};
template <class T> struct ONonDepUsingTmpl : BaseTmpl {
  using BaseTmpl::Tmpl;
  template <class X> struct N : X {
    template <class U> using I = Tmpl<U>;
  };
};
static_assert(ONonDepUsingTmpl<int>::N<OtherTmpl>::I<int>::v == 6);

template <class T> struct OConcreteTmpl : T {
  template <class Z> struct Tmpl {
    static constexpr int v = 6;
  };
  template <class X> struct N : X {
    template <class U> using I = Tmpl<U>;
  };
};
static_assert(OConcreteTmpl<BaseEnum>::N<OtherTmpl>::I<int>::v == 6);

struct OtherVT {
  template <class Z> static constexpr int vt = 90;
};
template <class T> struct OConcreteVT : T {
  template <class Z> static constexpr int vt = 60;
  template <class X> struct N : X {
    template <class U> using I = P<U, vt<U>>;
  };
};
static_assert(same<OConcreteVT<BaseEnum>::N<OtherVT>::I<int>, P<int, 60>>::v);

// 7. Two levels of nesting
template <class T> struct O2 : T {
  using T::V;
  template <class Y> struct M : Y {
    template <class X> struct N : X {
      template <class U> using I = P<U, (int)V>;
      template <class U, int K = (int)V> struct D {
        static constexpr int val = K;
      };
    };
  };
};
static_assert(same<O2<BaseEnum>::M<OtherEnum>::N<OtherEnum>::I<int>, P<int, 6>>::v);
static_assert(O2<BaseEnum>::M<OtherEnum>::N<OtherEnum>::D<int>::val == 6);

// 8. Non-template nested class with dependent base & pack-expanded `using Ts::V...;`
template <class T, class X> struct ONonTemplN : T {
  using T::V;
  struct N : X {
    template <class U> using I = P<U, (int)V>;
    static constexpr int f() { return (int)V; }
  };
};
static_assert(same<ONonTemplN<BaseEnum, OtherEnum>::N::I<int>, P<int, 6>>::v);
static_assert(ONonTemplN<BaseEnum, OtherEnum>::N::f() == 6);

template <class... Ts> struct OPack : Ts... {
  using Ts::V...;
  template <class X> struct N : X {
    template <class U> using I = P<U, (int)V>;
  };
};
static_assert(same<OPack<BaseEnum>::N<OtherEnum>::I<int>, P<int, 6>>::v);

// 9. Out-of-line definitions, partial specialization, lambda, local class, friend, private, sizeof, virtual, no-ADL
template <class T> struct OOut : T {
  using T::V;
  template <class X> struct N;
};
template <class T>
template <class X>
struct OOut<T>::N : X {
  template <class U> using I = P<U, (int)V>;
  static constexpr int f();
};
template <class T>
template <class X>
constexpr int OOut<T>::N<X>::f() {
  return (int)V;
}
static_assert(same<OOut<BaseEnum>::N<OtherEnum>::I<int>, P<int, 6>>::v);
static_assert(OOut<BaseEnum>::N<OtherEnum>::f() == 6);

template <class T> struct OPart;
template <class T> struct OPart<T *> : T {
  using T::V;
  template <class X> struct N : X {
    template <class U> using I = P<U, (int)V>;
  };
};
using RPart = OPart<BaseEnum *>::N<OtherEnum>::I<int>;
static_assert(same<RPart, P<int, 6>>::v);

template <class T> struct OLam : T {
  using T::V;
  template <class X> struct N : X {
    static constexpr int f() {
      auto lam = [](auto a) { return (int)V + a; };
      return lam(10);
    }
  };
};
static_assert(OLam<BaseEnum>::N<OtherEnum>::f() == 16);

template <class T> struct OLoc : T {
  using T::V;
  template <class X> static constexpr int g() {
    struct L : X {
      static constexpr int h() { return (int)V; }
    };
    return L::h();
  }
};
static_assert(OLoc<BaseEnum>::g<OtherEnum>() == 6);

template <class T> struct OFriend : T {
  using T::V;
  template <class X> struct N : X {
    friend constexpr int fr(N) { return (int)V; }
  };
};
static_assert(fr(OFriend<BaseEnum>::N<OtherEnum>{}) == 6);

template <class T> struct OPriv : T {
private:
  using T::V;

public:
  template <class X> struct N : X {
    template <class U> using I = P<U, (int)V>;
  };
};
static_assert(same<OPriv<BaseEnum>::N<OtherEnum>::I<int>, P<int, 6>>::v);

struct BaseNS {
  char mv[6];
};
struct OtherNS {
  char mv[9];
};
template <class T> struct ONS : T {
  using T::mv;
  template <class X> struct N : X {
    template <class U> using I = P<U, (int)sizeof(mv)>;
  };
};
static_assert(same<ONS<BaseNS>::N<OtherNS>::I<int>, P<int, 6>>::v);

struct BaseVirt {
  virtual constexpr int vf() const { return 1; }
};
template <class T> struct OVirt : T {
  using T::vf;
  constexpr int call() const { return vf(); }
};
struct SubVirt : OVirt<BaseVirt> {
  constexpr int vf() const override { return 2; }
};
constexpr SubVirt sv{};
static_assert(sv.call() == 2);

namespace adl_ns {
struct Tag {};
constexpr int af(Tag) { return 99; }
} // namespace adl_ns
struct BaseAdl {
  static constexpr int af(adl_ns::Tag) { return 6; }
};
struct OtherAdl {
  static constexpr int af(adl_ns::Tag) { return 9; }
};
template <class T> struct OAdl : T {
  using T::af;
  template <class X> struct N : X {
    static constexpr int f() { return af(adl_ns::Tag{}); }
  };
};
static_assert(OAdl<BaseAdl>::N<OtherAdl>::f() == 6);

// 10. Controls: non-dependent base, own member, own `using X::V;`, global fallback,
//     dependent `N::V` / `this->V`, and enclosing concrete member.
struct Fixed {
  enum { V = 5 };
};
template <class T> struct OFixed : T {
  using T::V;
  template <class X> struct N : Fixed, X {
    template <class U> using I = P<U, (int)V>;
  };
};
static_assert(same<OFixed<BaseEnum>::N<OtherEnum>::I<int>, P<int, 5>>::v);

template <class T> struct OOwn : T {
  using T::V;
  template <class X> struct N : X {
    enum { V = 7 };
    template <class U> using I = P<U, (int)V>;
  };
};
static_assert(same<OOwn<BaseEnum>::N<OtherEnum>::I<int>, P<int, 7>>::v);

template <class T> struct ONUsing : T {
  using T::V;
  template <class X> struct N : X {
    using X::V;
    template <class U> using I = P<U, (int)V>;
  };
};
static_assert(same<ONUsing<BaseEnum>::N<OtherEnum>::I<int>, P<int, 9>>::v);

constexpr int GlobalV = 4;
constexpr int gfn(int) { return 41; }
struct OtherGlobal {
  static constexpr int GlobalV = 99;
  static constexpr int gfn(int) { return 99; }
};
template <class X> struct NGlobal : X {
  template <class U> using I = P<U, GlobalV>;
  template <class U> using IG = P<U, gfn(U{})>;
  template <class U> static constexpr int call_g(U u) { return gfn(u); }
};
static_assert(same<NGlobal<OtherGlobal>::I<int>, P<int, 4>>::v);
static_assert(same<NGlobal<OtherGlobal>::IG<int>, P<int, 41>>::v);
static_assert(NGlobal<OtherGlobal>::call_g(1) == 41);

template <class T> struct OQual : T {
  using T::V;
  template <class X> struct N : X {
    template <class U> using IQ = P<U, (int)N::V>;
    constexpr int m() const { return (int)this->V; }
  };
};
static_assert(same<OQual<BaseEnum>::N<OtherEnum>::IQ<int>, P<int, 9>>::v);
static_assert(OQual<BaseEnum>::N<OtherEnum>{}.m() == 9);

template <class T> struct OConcrete : T {
  enum { V = 3 };
  static constexpr int cfn(int) { return 31; }
  static constexpr int cfn(double) { return 32; }
  template <class X> struct N : X {
    template <class U> using I = P<U, (int)V>;
    template <class U> static constexpr int call_c(U u) { return cfn(u); }
  };
};
struct OtherCfn {
  enum { V = 9 };
  static constexpr int cfn(int) { return 91; }
  static constexpr int cfn(double) { return 92; }
};
static_assert(same<OConcrete<BaseEnum>::N<OtherCfn>::I<int>, P<int, 3>>::v);
static_assert(OConcrete<BaseEnum>::N<OtherCfn>::call_c(1) == 31);
static_assert(OConcrete<BaseEnum>::N<OtherCfn>::call_c(1.0) == 32);
