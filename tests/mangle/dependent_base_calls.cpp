// WP-4413: the enclosing call or template-id keeps Clang's dependent spelling.
constexpr int with_default(int n, int m = 1) { return n + m; }
constexpr int fr(int n) { return n; }
constexpr int ov(int n) { return n; }
constexpr int ov(long n) { return (int)n; }
template<class T> constexpr int ft(T n) { return n; }
namespace NS {
constexpr int fr(int n) { return n; }
constexpr int ov(int n) { return n; }
constexpr int ov(long n) { return (int)n; }
}
template<int k> constexpr int fn() { return k; }
template<int k> constexpr int vt = k;
template<int k> struct WI { static constexpr int v = k; };
struct B {
  static constexpr int k = 1;
  static constexpr int sf(int n) { return n; }
  static constexpr int sf(long n) { return (int)n; }
  static constexpr int single(int n) { return n; }
};
template<class T> struct D : B, T {
  template<class U> requires (fr(D::k)>0) static void a() {}
  template<class U> requires (ov(D::k)>0) static void b() {}
  template<class U> requires (ft(D::k)>0) static void c() {}
  template<class U> requires (ft<int>(D::k)>0) static void d() {}
  template<class U> requires (sf(D::k)>0) static void e() {}
  template<class U> requires (B::sf(D::k)>0) static void f() {}
  template<class U> requires (B::single(D::k)>0) static void g() {}
  template<class U> requires (NS::fr(D::k)>0) static void h() {}
  template<class U> requires (NS::ov(D::k)>0) static void i() {}
  template<class U> requires (WI<D::k>::v>0) static void j() {}
  template<class U> requires (fn<D::k>()>0) static void l() {}
  template<class U> requires (vt<D::k>>0) static void m() {}
  template<class U> requires (with_default(D::k)>0) static void def() {}
  template<class U> requires (fr((int)D::k)>0) static void cast() {}
  template<class U> requires (fr(D::k + 1)>0) static void plus() {}
  template<class U> requires (fr(sizeof(D::k))>0) static void size() {}
  template<class U> requires (WI<sizeof(D::k)>::v>0) static void wisize() {}
  template<class U> requires (fr(NS::fr(D::k))>0) static void nested() {}
  template<class U> requires (single(D::k)>0) static void singlesf() {}
  template<class U> requires (fr(k)>0) static void inherited_unqualified() {}
  template<class U> requires (fr(B::k)>0) static void inherited_direct() {}
  template<class U> static void q(WI<D::k>) {}
  template<class U> requires ((fr)(D::k)>0) static void p() {}
  template<class U> requires ((::fr)(D::k)>0) static void r() {}
};
struct Empty {};
#define INSTANTIATE(f) template void D<Empty>::f<int>();
INSTANTIATE(a) INSTANTIATE(b) INSTANTIATE(c) INSTANTIATE(d) INSTANTIATE(e) INSTANTIATE(f)
INSTANTIATE(g) INSTANTIATE(h) INSTANTIATE(i) INSTANTIATE(j) INSTANTIATE(l) INSTANTIATE(m)
INSTANTIATE(def) INSTANTIATE(cast) INSTANTIATE(plus) INSTANTIATE(size) INSTANTIATE(wisize)
INSTANTIATE(nested) INSTANTIATE(singlesf) INSTANTIATE(inherited_unqualified) INSTANTIATE(inherited_direct)
INSTANTIATE(p) INSTANTIATE(r)
template void D<Empty>::q<int>(WI<1>);
