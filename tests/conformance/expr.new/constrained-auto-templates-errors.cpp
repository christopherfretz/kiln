// [expr.new]/2, [dcl.type.auto.deduct]: constrained placeholders in
// new-expressions inside templates check satisfaction at instantiation
// (including non-dependent initializers, braced initializers, pointers,
// decltype(auto), and default/NTTP concept arguments), act as substitution
// failures in requires-expressions, and reject missing/multiple arguments
// and arrays of auto without double-diagnosing.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 44:17 error "deduced type 'double' does not satisfy 'Fits'"
//@ diag: 41:46 note "because 'sizeof(double) <= 4' (8 <= 4) evaluated to false"
//@ diag: 45:17 error "deduced type 'double' does not satisfy 'Fits<4>'"
//@ diag: 41:46 note "because 'sizeof(double) <= 4' (8 <= 4) evaluated to false"
//@ diag: 50:13 error "new expression for type 'Small auto' requires a constructor argument"
//@ diag: 51:31 error "new expression for type 'Small auto' contains multiple constructor arguments"
//@ diag: 52:13 error "new expression for type 'Small auto' requires a constructor argument"
//@ diag: 53:31 error "new expression for type 'Small auto' contains multiple constructor arguments"
//@ diag: 54:27 error "cannot allocate array of 'auto'"
//@ diag: 59:13 error "new expression for type 'Same<T> auto' requires a constructor argument"
//@ diag: 60:33 error "new expression for type 'Same<T> auto' contains multiple constructor arguments"
//@ diag: 61:29 error "cannot allocate array of 'auto'"
//@ diag: 62:29 error "cannot allocate array of 'auto'"
//@ diag: 67:16 error "deduced type 'double' does not satisfy 'Same<int>'"
//@ diag: 99:3 note "in instantiation of function template specialization 'tmpl_arg<int, double>' requested here"
//@ diag: 40:44 note "because '__is_same(double, int)' evaluated to false"
//@ diag: 71:16 error "deduced type 'double' does not satisfy 'Same<int>'"
//@ diag: 100:3 note "in instantiation of function template specialization 'tmpl_nondep_init<int>' requested here"
//@ diag: 40:44 note "because '__is_same(double, int)' evaluated to false"
//@ diag: 75:16 error "deduced type 'double' does not satisfy 'Same<int>'"
//@ diag: 101:3 note "in instantiation of function template specialization 'tmpl_braced<int>' requested here"
//@ diag: 40:44 note "because '__is_same(double, int)' evaluated to false"
//@ diag: 79:16 error "deduced type 'double' does not satisfy 'Same<int>'"
//@ diag: 102:3 note "in instantiation of function template specialization 'tmpl_ptr<int, double>' requested here"
//@ diag: 40:44 note "because '__is_same(double, int)' evaluated to false"
//@ diag: 83:16 error "deduced type 'double' does not satisfy 'Same<int>'"
//@ diag: 103:3 note "in instantiation of function template specialization 'tmpl_decltype<int, double>' requested here"
//@ diag: 40:44 note "because '__is_same(double, int)' evaluated to false"

template <class T> concept Small = sizeof(T) <= 4;
template <class T, class U> concept Same = __is_same(T, U);
template <class T, int N = 4> concept Fits = sizeof(T) <= N;

void test_default_and_nttp_args() {
  auto d1 = new Fits auto(1.0);
  auto d2 = new Fits<4> auto(1.0);
  (void)d1; (void)d2;
}

void test_arity_and_array() {
  auto b1 = new Small auto;
  auto b2 = new Small auto(1, 2);
  auto b3 = new Small auto{};
  auto b4 = new Small auto{1, 2};
  auto b5 = new Small auto[2];
  (void)b1; (void)b2; (void)b3; (void)b4; (void)b5;
}

template <class T, int N> void test_dep_arity_and_array() {
  auto c1 = new Same<T> auto;
  auto c2 = new Same<T> auto(1, 2);
  auto c3 = new Same<T> auto[N];
  auto c4 = new Same<T> auto[2][N];
  (void)c1; (void)c2; (void)c3; (void)c4;
}

template <class T> void tmpl_arg(auto x) {
  auto p = new Same<T> auto(x);
  (void)p;
}
template <class T> void tmpl_nondep_init() {
  auto p = new Same<T> auto(1.0);
  (void)p;
}
template <class T> void tmpl_braced() {
  auto p = new Same<T> auto{1.0};
  (void)p;
}
template <class T> void tmpl_ptr(auto *x) {
  auto p = new Same<T> auto *(x);
  (void)p;
}
template <class T> void tmpl_decltype(auto x) {
  auto p = new Same<T> decltype(auto)(x);
  (void)p;
}

template <class T>
constexpr bool can_new_small = requires(T x) { new Small auto(x); };
static_assert(can_new_small<int>);
static_assert(!can_new_small<double>);

template <class T, class U>
constexpr bool can_new_same = requires(U x) { new Same<T> auto(x); };
static_assert(can_new_same<int, int>);
static_assert(!can_new_same<int, double>);

void instantiate() {
  double d = 1.0;
  tmpl_arg<int>(1.0);
  tmpl_nondep_init<int>();
  tmpl_braced<int>();
  tmpl_ptr<int>(&d);
  tmpl_decltype<int>(1.0);
}
