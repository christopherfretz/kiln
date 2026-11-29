// Written references for lambda requires-clauses (template-head and trailing,
// both in a template and outside one) and for enclosing-dependent names in
// generic lambda bodies (spec/ast.md §18.3, §18.9, §18.12, WP-3718):
// - Names in a lambda's template-head, template-head requires-clause, trailing
//   return type, and trailing requires-clause are enclosed by the lambda's
//   call operator (`in=...::(lambda)::operator()`), with §18.12 found sets and
//   §18.9 `spec=` rows when constraints are checked (via call or conversion to
//   function pointer).
// - In a generic lambda inside a template, names whose dependence comes only
//   from enclosing template parameters get their `DEPENDENT` pattern entry,
//   found set, and per-specialization row keyed by the enclosing specialization
//   whether or not the lambda is ever called; names depending on the lambda's
//   own parameters get rows keyed by each call-operator specialization when
//   called.
//@ written-refs: lambda-requires-and-enclosing.refs
//@ std: c++26
namespace n {
template <class T> concept C = true;
struct A {
  using ty = int;
  static constexpr int k = 1;
  constexpr int m() const { return 1; }
  constexpr int operator+(const A &) const { return 1; }
};
constexpr int g(int) { return 1; }
constexpr int g(A) { return 2; }
constexpr int ov(int) { return 1; }
constexpr int ov(A) { return 2; }
constexpr int adl_f(A) { return 3; }
template <class X> constexpr int ft(X) { return 4; }
} // namespace n
constexpr int adl_f(int) { return 0; }

template <class T> void f(T t) {
  auto l1 = []<class U>(U u) requires (n::C<U> && n::ov(U{}) > 0 && requires { u.m(); }) { return u; };
  auto l1h = []<class U> requires (n::C<U> && adl_f(U{}) > 0) (U u) { return u; };
  auto l2_called = [&](auto x) { return n::g(1) + n::ov(T{}) + adl_f(t) + n::ft(T{}) + t.m() + T::k + (t + t) + x.m(); };
  auto l2_shape2 = [](auto x) { return n::g(T{}) + x; };
  auto l2_shape2_uncalled = [](auto x) { return n::g(T{}) + x; };
  auto l2_uncalled = [&](auto x) {
    typename T::ty v = n::ov(T{}) + adl_f(t) + n::ft(T{}) + t.m() + T::k + (t + t);
    return v + x;
  };
  auto l3 = [&](auto x) requires (n::C<T> && n::ov(T{}) > 0 && requires { t.m(); }) { return x; };
  auto l3_uncalled = [&](auto x) requires (n::C<T> && n::ov(T{}) > 0) { return x; };
  auto l3h = []<class U> requires (n::C<T> && n::ov(T{}) > 0 && n::ov(U{}) > 0) (U u) { return u; };
  auto l_conv = []<class U>(U u) requires (n::ov(U{}) > 0) { return u; };
  n::A (*fp)(n::A) = l_conv;
  auto l_ret = []<class U = typename T::ty>(U u) -> typename T::ty { return u; };
  (void)l2_shape2_uncalled;
  (void)l2_uncalled;
  (void)l3_uncalled;
  (void)fp;
  l1(t);
  l1h(t);
  l2_called(t);
  l2_shape2(1);
  l3(1);
  l3h(t);
  l_ret(1);
}
template void f<n::A>(n::A);

void non_templ() {
  auto nl1 = []<class U>(U u) requires (n::C<U> && n::ov(U{}) > 0) { return u; };
  auto nl2 = []<class U> requires (n::C<U> && adl_f(U{}) > 0) (U u) { return u; };
  auto nl3 = []<class U>(U u) requires n::C<int> { return u; };
  nl1(n::A{});
  nl2(n::A{});
  nl3(1);
}

template <class T> void nested(T t) {
  auto outer = [&](auto x) requires (n::C<T> && n::ov(T{}) > 0) {
    auto inner = [&](auto y) requires (n::C<T> && requires { x.m(); y.m(); }) {
      return n::ov(T{}) + x.m() + y.m();
    };
    return inner(t);
  };
  auto outer_uncalled = [&](auto x) {
    auto inner_uncalled = [&](auto y) {
      typename T::ty v = n::ov(T{}) + t.m();
      return v + x + y;
    };
    (void)inner_uncalled;
    return x;
  };
  (void)outer_uncalled;
  outer(t);
}
template void nested<n::A>(n::A);

template <class T> struct Box {
  int mem_f(int) { return 1; }
  int mem_f(n::A) { return 2; }
  void run(T t) {
    auto bm1 = []<class U> requires (n::C<typename T::ty> && n::ov(U{}) > 0) (U u) { return u; };
    auto bm2 = [this](auto x) { return this->mem_f(T{}) + n::ov(T{}) + x; };
    auto bm3 = [&](auto x) requires (n::C<typename T::ty> && n::ov(T{}) > 0) { return x; };
    (void)bm2;
    bm1(t);
    bm3(1);
  }
  void run_def(int a = [](auto x) { return n::ov(T{}) + x; }(1)) { (void)a; }
  int dmi = [](auto x) { return n::ov(T{}) + x; }(1);
};
void use_box() {
  Box<n::A> b;
  b.run(n::A{});
  b.run_def();
}
