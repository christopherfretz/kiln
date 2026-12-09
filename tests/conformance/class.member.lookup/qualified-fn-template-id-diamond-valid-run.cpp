// [class.member.lookup]/6, [temp.names]/1, [temp.local]/4: valid qualified
// and unqualified template-ids through non-virtual static diamonds, virtual
// diamonds, using-declarations, class template diamonds, namespace-scope
// overloads, and SFINAE probes.
//@ expect: run
//@ args: -std=c++20

// 1. Static member function templates (overloaded + non-template static)
//    through a non-virtual diamond.
struct S {
  template<class T> static int g(T x) { return static_cast<int>(x) + 1; }
  template<class T> static int g(T x, int y) { return static_cast<int>(x) + y + 10; }
  static int g(int x, int y, int z) { return x + y + z; }
};
struct SB1 : S {};
struct SB2 : S {};
struct SD : SB1, SB2 {};

// 2. Non-static member function template resolved by using-declaration or
//    virtual diamond.
struct A {
  template<class T> int ns(T x) const { return static_cast<int>(x) + 100; }
};
struct B1 : A {};
struct B2 : A {};
struct DAmbig : B1, B2 {};
struct DUsing : B1, B2 {
  using B1::ns;
};
struct VB1 : virtual A {};
struct VB2 : virtual A {};
struct VD : VB1, VB2 {
  int f(int x) const { return VD::ns<int>(x) + ns<int>(x); }
};

// 3. Mixed static template + non-static overload resolved by using-declaration
//    or virtual diamond.
struct M2 {
  template<class T> static int mix2(T x) { return static_cast<int>(x) + 50; }
  int mix2(int x, int y) const { return x + y; }
};
struct M2B1 : M2 {};
struct M2B2 : M2 {};
struct M2DUsing : M2B1, M2B2 {
  using M2B1::mix2;
};
struct M2VB1 : virtual M2 {};
struct M2VB2 : virtual M2 {};
struct M2VD : M2VB1, M2VB2 {};

// 4. Distinct base classes merged via using-declarations.
struct A1 { template<class T> static int k(T x) { return static_cast<int>(x) + 20; } };
struct A2 { template<class T> static int k(T x, int y) { return static_cast<int>(x) + y + 30; } };
struct D2Ambig : A1, A2 {};
struct D2Using : A1, A2 {
  using A1::k;
  using A2::k;
};

// 5. Class template diamond with static member function template.
template<class T> struct TA {
  template<class U> static int tg(U x) { return static_cast<int>(x) + sizeof(T); }
};
template<class T> struct TB1 : TA<T> {};
template<class T> struct TB2 : TA<T> {};
template<class T> struct TD : TB1<T>, TB2<T> {
  static int call(int x) { return TD::template tg<int>(x); }
};

// 6. Member class & alias templates through a non-virtual diamond, and
//    [temp.local]/4 injected-class-names of specializations of one template.
struct MT {
  template<class T> struct Inner { T v; };
  template<class T> using Alias = T;
};
struct MTB1 : MT {};
struct MTB2 : MT {};
struct MTD : MTB1, MTB2 {
  Inner<int> i;
  Alias<int> a;
  MTD::Inner<int> i2;
  MTD::Alias<int> a2;
};
template<class T> struct Inj { T x; };
struct InjD : Inj<int>, Inj<long> {};
template<class U> typename U::template Inj<char> make_inj(char c) { return {c}; }

// 7. Namespace-scope overloaded function templates via using-directives and
//    inline namespaces.
namespace NS1 { template<class T> int nf(T x) { return static_cast<int>(x) + 1; } }
namespace NS2 { template<class T> int nf(T x, int y) { return static_cast<int>(x) + y + 2; } }
using namespace NS1;
using namespace NS2;
namespace Wrap {
  template<class T> int wf(T x) { return static_cast<int>(x) + 3; }
  inline namespace Inl {
    template<class T> int wf(T x, int y) { return static_cast<int>(x) + y + 4; }
  }
}

// 8. Dependent `template` keyword and SFINAE probes.
template<class U> int dep_g(int x) { return U::template g<int>(x); }
template<class U> concept HasAddr = requires { &U::template ns<int>; };
template<class U> concept HasK = requires { U::template k<int>(1); };
template<class U> concept HasG = requires { U::template g<int>(1); };
static_assert(!HasAddr<DAmbig>);
static_assert(HasAddr<DUsing>);
static_assert(HasAddr<VD>);
static_assert(!HasK<D2Ambig>);
static_assert(HasK<D2Using>);
static_assert(HasG<SD>);

int main() {
  int (*sp)(int) = &SD::g<int>;
  if (SD::g<int>(5) != 6) return 1;
  if (SD::template g<int>(5) != 6) return 2;
  if (SD::g<int>(2, 3) != 15) return 3;
  if (SD::g(1, 2, 3) != 6) return 4;
  if (sp(5) != 6) return 5;
  if (dep_g<SD>(5) != 6) return 6;

  int (A::*pm_using)(int) const = &DUsing::ns<int>;
  DUsing du;
  if ((static_cast<const B1&>(du).*pm_using)(7) != 107) return 7;

  VD vd;
  int (A::*pm_virt)(int) const = &VD::ns<int>;
  if (vd.f(3) != 206) return 8;
  if ((vd.*pm_virt)(4) != 104) return 9;

  if (M2DUsing::mix2<int>(7) != 57) return 10;
  if (M2VD::mix2<int>(8) != 58) return 11;

  if (D2Using::k<int>(1) != 21) return 12;
  if (D2Using::k<int>(1, 2) != 33) return 13;

  if (TD<char>::tg<int>(4) != 5) return 14;
  if (TD<char>::template tg<int>(4) != 5) return 15;
  if (TD<char>::call(4) != 5) return 16;

  MTD mtd{{}, {}, {1}, 2, {3}, 4};
  if (mtd.i.v + mtd.a + mtd.i2.v + mtd.a2 != 10) return 17;
  InjD::Inj<char> ic = make_inj<InjD>('Z');
  if (ic.x != 'Z') return 18;

  if (nf<int>(5) != 6 || nf<int>(5, 6) != 13) return 19;
  if (Wrap::wf<int>(5) != 8 || Wrap::wf<int>(5, 6) != 15) return 20;
  return 0;
}
