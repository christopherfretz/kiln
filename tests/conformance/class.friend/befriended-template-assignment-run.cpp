// [class.copy.assign]/2,4, [class.friend]/1, [temp.friend]/1: a friend
// declaration of a class's member template `operator=` leaves the class its
// implicit copy and move assignment operators, which win over the template
// for an argument of the class (WP-6009).
//@ expect: run
//@ std: c++20
//@ stdout: M 2 2 2 2 2 2
//@ stdout: nested 2 namespace 2 union 2 spec 2 2 forward 2
//@ stdout: constrained 2 auto 2 derived 2 3 member 2 3
//@ stdout: user 2 template 2 9
//@ stdout: pointer 2 2 constant 2 2 2
extern "C" int printf(const char *, ...);
struct M { template<class U> M& operator=(const U&) { k = 99; return *this; } int k; };
struct Z { template<class U> friend M& M::operator=(const U&); };
struct Z2 { template<class U> friend M& M::operator=(const U&); };

struct O { struct I { template<class U> I& operator=(const U&) { k = 99; return *this; } int k; }; };
struct ZO { template<class U> friend O::I& O::I::operator=(const U&); };
namespace n { struct N { template<class U> N& operator=(const U&) { k = 99; return *this; } int k; }; }
struct ZN { template<class U> friend n::N& n::N::operator=(const U&); };
union Un { template<class U> Un& operator=(const U&) { k = 99; return *this; } int k; };
struct ZU { template<class U> friend Un& Un::operator=(const U&); };

template<class T> struct MT { template<class U> MT& operator=(const U&) { k = 99; return *this; } int k; };
template<class T> struct ZT { template<class U> friend MT<T>& MT<T>::operator=(const U&); };
ZT<int> zi;
ZT<long> zl;

// The move assignment operator is taken by the template too.
struct F { template<class U> F& operator=(U&&) { k = 99; return *this; } int k; };
struct ZF { template<class U> friend F& F::operator=(U&&); };

template<class T> concept Any = sizeof(T) > 0;
struct C { template<Any U> C& operator=(const U&) { k = 99; return *this; } int k; };
struct ZC { template<Any U> friend C& C::operator=(const U&); };
struct Au { Au& operator=(const auto&) { k = 99; return *this; } int k; };
struct ZA { friend Au& Au::operator=(const auto&); };

struct D : M { int j; };
struct H { M m; int j; };

struct Us { template<class U> Us& operator=(const U&) { k = 99; return *this; } Us& operator=(const Us&); int k; };
struct ZUs { template<class U> friend Us& Us::operator=(const U&); };
Us& Us::operator=(const Us& o) { k = o.k; return *this; }

// A template that takes no object of the class: the assignment is valid only
// through the implicit operator, in a derived class too.
struct Pt { template<class U> Pt& operator=(const U*) { k = 99; return *this; } int k; };
struct ZPt { template<class U> friend Pt& Pt::operator=(const U*); };
struct DPt : Pt { int j; };

// The value of a constant.
struct Cx { template<class U> constexpr Cx& operator=(const U&) { k = 99; return *this; } int k; };
struct ZCx { template<class U> friend constexpr Cx& Cx::operator=(const U&); };
struct HCx { Cx m; };
constexpr int by_copy() { Cx a{1}; const Cx b{2}; a = b; return a.k; }
constexpr int by_member() { HCx a{{1}}; const HCx b{{2}}; a = b; return a.m.k; }
constexpr int by_move() { Cx a{1}, b{2}; a = static_cast<Cx&&>(b); return a.k; }
constexpr int copied = by_copy(), member = by_member(), moved = by_move();

// The friend grant holds.
struct G { template<class U> G& operator=(const U& u); int k; };
class P { int p = 9; template<class U> friend G& G::operator=(const U&); };
template<class U> G& G::operator=(const U& u) { k = u.p; return *this; }

template<class T> int copy() { T a{1}; const T b{2}; a = b; return a.k; }
template<class T> int move() { T a{1}, b{2}; a = static_cast<T&&>(b); return a.k; }
int main() {
  M a{1}, d{1}; M b{2}; const M c{2};
  a = b;
  d.operator=(c);
  M& (M::*pm)(const M&) = &M::operator=;
  M e{1};
  (e.*pm)(c);
  printf("M %d %d %d %d %d %d\n", copy<M>(), move<M>(), a.k, d.k, e.k, (M{1} = c).k);
  printf("nested %d namespace %d union %d spec %d %d forward %d\n", copy<O::I>(), copy<n::N>(), copy<Un>(), copy<MT<int>>(), copy<MT<long>>(), move<F>());
  D x, y; x.k = 1; x.j = 1; y.k = 2; y.j = 3;
  const D& yr = y;
  x = yr;
  H h{{1}, 1}; const H i{{2}, 3};
  h = i;
  printf("constrained %d auto %d derived %d %d member %d %d\n", copy<C>(), copy<Au>(), x.k, x.j, h.m.k, h.j);
  G g{1}, g2{1}; P p; const G g3{2};
  g2 = g3;
  g = p;
  printf("user %d template %d %d\n", copy<Us>(), g2.k, g.k);
  DPt u, v; u.k = 1; v.k = 2; v.j = 3;
  const DPt& vr = v;
  u = vr;
  printf("pointer %d %d constant %d %d %d\n", copy<Pt>(), u.k, copied, member, moved);
}
