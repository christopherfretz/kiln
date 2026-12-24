// [temp.friend]/1, [class.copy.assign]/2,4: `friend M& M::operator=(const M&)`
// names the class's implicit copy assignment operator, a non-template member,
// also when nothing has used it yet, and not the specialization of a member
// template with the same type; so its `constexpr` agrees. The move assignment
// operator and the destructor likewise. In the body of the class, where no
// implicit member exists yet, the template's specialization is the friend
// (WP-6009).
//@ expect: run
//@ std: c++20
//@ stdout: 2 2 2 2 2 2 2 5
extern "C" int printf(const char *, ...);
#define T(M) template<class U> M& operator=(const U&) noexcept { k = 99; return *this; }
struct A { T(A) int k; };
class ZA { friend constexpr A& A::operator=(const A&) noexcept; };
struct B { template<class U> B& operator=(U&&) noexcept { k = 99; return *this; } int k; };
class ZB { friend constexpr B& B::operator=(B&&) noexcept; };
struct C { T(C) int k; };
template<class X> class ZC { friend constexpr X& X::operator=(const X&) noexcept; };
ZC<C> zc;
template<class X> struct MT { T(MT) int k; };
class ZM { friend constexpr MT<int>& MT<int>::operator=(const MT<int>&) noexcept; };
struct D { T(D) template<class U> void f(U); int k; };
class ZD { friend constexpr D::~D(); };
// Both a member template and the implicit operator befriended by one class.
struct E { T(E) int k; };
class ZE { template<class U> friend E& E::operator=(const U&) noexcept; friend constexpr E& E::operator=(const E&) noexcept; };
// The befriended specialization keeps its access.
struct G { template<class U> constexpr G& operator=(const U&) noexcept; int k; };
class ZG { static constexpr int p = 5; friend constexpr G& G::operator=<G>(const G&) noexcept; };
template<class U> constexpr G& G::operator=(const U&) noexcept { k = ZG::p; return *this; }
struct S { int i; S& operator=(const S& o) noexcept { i = o.i; return *this; } };
struct I { T(I) class Z { friend I& I::operator=(const I&) noexcept; }; int k; S s; };
template<class M> int copy() { M a{1}; const M b{2}; a = b; return a.k; }
int main() {
  B a{1}, b{2};
  a = static_cast<B&&>(b);
  G g{1};
  g.operator=<G>(g);
  printf("%d %d %d %d %d %d %d %d\n", copy<A>(), a.k, copy<C>(), copy<MT<int>>(), copy<D>(), copy<E>(), copy<I>(), g.k);
}
