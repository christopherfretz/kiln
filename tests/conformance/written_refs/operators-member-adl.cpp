// WP-3791 (spec/ast.md §18.13.7): member operator rows in both the main table
// and the per-specialization table carry the associated ADL set that non-member
// lookup ([over.match.oper]/3.2, [expr.await]/3.3) ran with, except for the
// four member-only operators (`=`, `[]`, `()`, `->`), which run no non-member
// lookup and carry no set.
//@ std: c++20
//@ written-refs: operators-member-adl.refs
namespace std {
template <class R, class... A> struct coroutine_traits {
  using promise_type = typename R::promise_type;
};
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> {
  static coroutine_handle from_address(void *) noexcept { return {}; }
  void *address() const noexcept { return nullptr; }
};
template <class P> struct coroutine_handle : coroutine_handle<> {
  static coroutine_handle from_address(void *) noexcept { return {}; }
};
} // namespace std

struct Ready {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  int await_resume() const noexcept { return 1; }
};

struct Tag {};

namespace n2 {
struct Ord {
  bool operator<(int) const { return true; }
};
struct DTag : Tag {};
} // namespace n2

struct B {
  int v;
  bool operator==(B) const { return true; }
  bool operator==(Tag) const { return true; }
  n2::Ord operator<=>(B) const { return {}; }
  int operator+(B) const { return 1; }
  int operator&(B) const { return 1; }
  bool operator&&(B) const { return true; }
  bool operator||(B) const { return true; }
  int operator,(B) const { return 1; }
  int operator-() const { return 1; }
  bool operator!() const { return true; }
  int operator++() { return 1; }
  int operator--() { return 1; }
  int operator++(int) { return 1; }
  int operator--(int) { return 1; }
  int operator*() const { return 1; }
  int operator&() const { return 1; }
  int operator~() const { return 1; }
  B &operator+=(B) { return *this; }
  B &operator-=(B) { return *this; }
  int operator->*(Tag) const { return 1; }
  Ready operator co_await() const { return {}; }
  B &operator=(B) { return *this; }
  int operator[](int) const { return 1; }
  int operator()(int) const { return 1; }
  B *operator->() { return this; }
};

namespace n1 {
struct D1 : B {};
} // namespace n1

struct Task {
  struct promise_type {
    Task get_return_object() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};

// Repro from WP-3791:
B b_glob{1};
n1::D1 d_glob{2};
auto r1 = b_glob == d_glob;

template <class T, class U> auto dep_eq(T x, U y) { return x == y; }
template <class T, class U> auto dep_ne(T x, U y) { return x != y; }
template <class T, class U> auto dep_rev(T x, U y) { return x == y; }
template <class T, class U> auto dep_cmp(T x, U y) { return x <=> y; }
template <class T, class U> auto dep_lt(T x, U y) { return x < y; }
template <class T, class U> auto dep_add(T x, U y) { return x + y; }
template <class T, class U> auto dep_bitand(T x, U y) { return x & y; }
template <class T, class U> auto dep_land(T x, U y) { return x && y; }
template <class T, class U> auto dep_lor(T x, U y) { return x || y; }
template <class T, class U> auto dep_comma(T x, U y) { return (x, y); }
template <class T> auto dep_neg(T x) { return -x; }
template <class T> auto dep_not(T x) { return !x; }
template <class T> auto dep_preinc(T x) { return ++x; }
template <class T> auto dep_predec(T x) { return --x; }
template <class T> auto dep_postinc(T x) { return x++; }
template <class T> auto dep_postdec(T x) { return x--; }
template <class T> auto dep_deref(T x) { return *x; }
template <class T> auto dep_addr(T x) { return &x; }
template <class T> auto dep_bitnot(T x) { return ~x; }
template <class T, class U> auto dep_addassign(T &x, U y) { return x += y; }
template <class T, class U> auto dep_subassign(T &x, U y) { return x -= y; }
template <class T> auto dep_addassign_list(T &x) { return x += {1}; }
template <class T, class U> auto dep_pm(T x, U y) { return x ->* y; }
template <class T> Task dep_coawait(T x) { co_await x; }
template <class... Ts> auto dep_fold(Ts... xs) { return (xs + ...); }
template <class T, class U> auto dep_assign(T &x, U y) { return x = y; }
template <class T> auto dep_sub(T x) { return x[0]; }
template <class T> auto dep_call(T x) { return x(0); }
template <class T> auto dep_arrow(T x) { return x->v; }

Task direct_coawait(n1::D1 d) { co_await d; }

void use_all(B b, n1::D1 d, n2::DTag dt) {
  (void)(b == d);
  (void)dep_eq(b, d);
  (void)(b != d);
  (void)dep_ne(b, d);
  (void)(dt == b);
  (void)dep_rev(dt, b);
  (void)(b <=> d);
  (void)dep_cmp(b, d);
  (void)(b < d);
  (void)dep_lt(b, d);
  (void)(b + d);
  (void)dep_add(b, d);
  (void)(b & d);
  (void)dep_bitand(b, d);
  (void)(b && d);
  (void)dep_land(b, d);
  (void)(b || d);
  (void)dep_lor(b, d);
  (void)(b, d);
  (void)dep_comma(b, d);
  (void)(-d);
  (void)dep_neg(d);
  (void)(!d);
  (void)dep_not(d);
  (void)(++d);
  (void)dep_preinc(d);
  (void)(--d);
  (void)dep_predec(d);
  (void)(d++);
  (void)dep_postinc(d);
  (void)(d--);
  (void)dep_postdec(d);
  (void)(*d);
  (void)dep_deref(d);
  (void)(&d);
  (void)dep_addr(d);
  (void)(~d);
  (void)dep_bitnot(d);
  (void)(b += d);
  (void)dep_addassign(b, d);
  (void)(b -= d);
  (void)dep_subassign(b, d);
  (void)(d += {1});
  (void)dep_addassign_list(d);
  (void)(d ->* dt);
  (void)dep_pm(d, dt);
  (void)direct_coawait(d);
  (void)dep_coawait(d);
  (void)dep_fold(b, d);
  (void)(b = d);
  (void)dep_assign(b, d);
  (void)(d[0]);
  (void)dep_sub(d);
  (void)(d(0));
  (void)dep_call(d);
  (void)(d->v);
  (void)dep_arrow(d);
}
