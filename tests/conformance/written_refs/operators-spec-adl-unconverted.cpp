// WP-3789 (spec/ast.md §18.13.7): a specialization's operator row computes its
// ADL associated set on the unconverted substituted operands, matching the
// main-table path for a non-dependent operator with the same operand types.
//@ std: c++20
//@ written-refs: operators-spec-adl-unconverted.refs
struct B {
  int v;
};
namespace n1 {
struct D1 : B {};
} // namespace n1
bool operator==(B, B) { return true; }
int operator+(B, B) { return 1; }
int operator-(B) { return 1; }
bool operator!(B) { return true; }
int operator++(B) { return 1; }
int operator++(B, int) { return 1; }
B &operator+=(B &a, B) { return a; }
int operator-=(B, B) { return 1; }

namespace n2 {
struct X {};
} // namespace n2
struct W {
  W(n2::X) {}
};
bool operator==(W, W) { return true; }

namespace n3 {
struct Sub {
  int operator[](int) const { return 0; }
  int operator()(int) const { return 0; }
  B *operator->() { return &b; }
  B b;
};
} // namespace n3

struct BaseOrd {};
bool operator<(BaseOrd, int) { return true; }
namespace n4 {
struct DerivedOrd : BaseOrd {};
struct C : B {};
DerivedOrd operator<=>(B, B) { return {}; }
bool operator==(B, int) { return true; }
} // namespace n4

struct BiBase {
  operator int() const { return 1; }
};
namespace n5 {
struct BiDer : BiBase {};
} // namespace n5

namespace n6 {
struct D6 : B {};
int operator*(B, B) { return 7; }
} // namespace n6

template <class T> auto pe(T x) { return x == x; }
template <class T> auto dep_add(T x) { return x + x; }
template <class T> auto dep_eq_w(T x) { return x == x; }
template <class T> auto dep_neg(T x) { return -x; }
template <class T> auto dep_not(T x) { return !x; }
template <class T> auto dep_preinc(T x) { return ++x; }
template <class T> auto dep_postinc(T x) { return x++; }
template <class T> auto dep_addassign(B &a, T y) { a += y; return a; }
template <class T> auto dep_subassign_list(T a) { return a -= {1}; }
template <class T> auto dep_sub(T x) { return x[0]; }
template <class T> auto dep_call(T x) { return x(0); }
template <class T> auto dep_arrow(T x) { return x->v; }
template <class T> auto dep_ne(T x) { return x != x; }
template <class T> auto dep_rev(T x) { return 1 == x; }
template <class T> auto dep_lt(T x) { return x < x; }
template <class... Ts> auto dep_fold(Ts... xs) { return (xs + ...); }
template <class T> auto dep_bi(T x) { return x + 1; }
template <class U, class T> auto dep_cast(T x) { return U(x) == U(x); }
template <class T> auto dep_mul(T x) { return x * x; }

auto r1 = pe(n1::D1{});
n1::D1 d_global;
auto r2 = d_global == d_global;

void use_all(B b, n1::D1 d, n2::X x, n3::Sub s, n4::C c, n5::BiDer bd, n6::D6 d6) {
  (void)dep_add(d);
  (void)(d + d);
  (void)dep_eq_w(x);
  (void)(x == x);
  (void)dep_neg(d);
  (void)(-d);
  (void)dep_not(d);
  (void)(!d);
  (void)dep_preinc(d);
  (void)(++d);
  (void)dep_postinc(d);
  (void)(d++);
  (void)dep_addassign(b, d);
  (void)(b += d);
  (void)dep_subassign_list(d);
  (void)(d -= {1});
  (void)dep_sub(s);
  (void)(s[0]);
  (void)dep_call(s);
  (void)(s(0));
  (void)dep_arrow(s);
  (void)(s->v);
  (void)dep_ne(d);
  (void)(d != d);
  (void)dep_rev(c);
  (void)(1 == c);
  (void)dep_lt(c);
  (void)(c < c);
  (void)dep_fold(d, d);
  (void)dep_bi(bd);
  (void)(bd + 1);
  (void)dep_cast<B>(d);
  (void)(B(d) == B(d));
  (void)dep_mul(d6);
  (void)(d6 * d6);
}
