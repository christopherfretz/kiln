// [dcl.type.class.deduct]/1, [temp.inst]/7 (WP-3912): a variable template
// whose declared type is a placeholder for a deduced class type (including one
// naming a template template parameter) deduces its specialization type from
// its substituted initializer at instantiation (direct-init, copy-init,
// list-init, const/constexpr, default-init, partial specialization). A
// value-dependent-only initializer (`template <int N> inline H2 vn(N)`)
// deduces eagerly as `H2<int>`. Found by a tooling client.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 8 8 4 8 2 1 7 42 4 8
extern "C" int printf(const char *, ...);

template <class T> struct H2 {
  T v;
  constexpr H2(T x) : v(x) {}
};

template <class T = int> struct Def {
  T v = 7;
  constexpr Def() = default;
};

template <template <class> class TT> inline TT vt(1.5);
template <template <class> class TT> inline TT vu = TT(1.5);
template <class T> inline H2 vd(T{});
template <class T> inline H2 vl{T{}};
template <class T> inline const H2 vc(T{});
template <class T> constexpr H2 vce(T{});
template <template <class> class TT> inline TT vdef;
template <int N> inline H2 vn(N);

template <class T> inline H2 vp = T{};
template <class T> inline H2 vp<T *> = T{};

static_assert(__is_same(decltype(vt<H2>), H2<double>));
static_assert(__is_same(decltype(vu<H2>), H2<double>));
static_assert(__is_same(decltype(vd<int>), H2<int>));
static_assert(__is_same(decltype(vl<double>), H2<double>));
static_assert(__is_same(decltype(vc<short>), const H2<short>));
static_assert(__is_same(decltype(vce<char>), const H2<char>));
static_assert(__is_same(decltype(vdef<Def>), Def<int>));
static_assert(__is_same(decltype(vn<42>), H2<int>));
static_assert(__is_same(decltype(vp<int>), H2<int>));
static_assert(__is_same(decltype(vp<double *>), H2<double>));

int a = sizeof(vt<H2>.v);
int b = sizeof(vu<H2>.v);
int c = sizeof(vd<int>.v);
int d = sizeof(vl<double>.v);
int e = sizeof(vc<short>.v);
int f = sizeof(vce<char>.v);
int g = vdef<Def>.v;
int h = vn<42>.v;
int i = sizeof(vp<int>.v);
int j = sizeof(vp<double *>.v);

int main() {
  printf("%d %d %d %d %d %d %d %d %d %d\n", a, b, c, d, e, f, g, h, i, j);
}
