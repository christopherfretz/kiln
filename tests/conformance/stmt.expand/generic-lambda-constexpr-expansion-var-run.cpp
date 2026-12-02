// [stmt.expand], [basic.def.odr]/5, [expr.prim.lambda.capture]/7-8: returning
// a `constexpr` expansion variable `I` (or iteration local `constexpr int K`)
// by value from a generic lambda without a capture-default is not an odr-use
// (lvalue-to-rvalue conversion applies when the deduced return type is
// resolved at instantiation), in both non-template and template functions, at
// compile time and run time (WP-4011).
//@ expect: run
//@ std: c++26
//@ strict-diags
//@ oracle: gcc
//@ requires: clang>=23

struct Pair { int a; int b; };
struct S { int v; };

// Basic repro in a non-template function.
constexpr int a_basic() {
  int r = 0;
  template for (constexpr int I : {5})
    r += [](auto) { return I; }(0);
  return r;
}

// Multiple iterations, both abbreviated `(auto)` and explicit `<class T>(T)`.
constexpr int a_multi() {
  int r = 0;
  template for (constexpr int I : {1, 2, 5}) {
    r += [](auto) { return I; }(0);
    r += []<class T>(T) { return I; }(0);
  }
  return r;
}

// Inside a function template's `template for`.
template <class U>
constexpr int a_tmpl() {
  int r = 0;
  template for (constexpr int I : {1, 2, 5}) {
    r += [](auto) { return I; }(U{});
    r += []<class T>(T) { return I; }(U{});
  }
  return r;
}

// Non-generic lambda in `template for`.
constexpr int a_nongeneric() {
  int r = 0;
  template for (constexpr int I : {1, 2, 5})
    r += []() { return I; }();
  return r;
}

// Local `constexpr int K = I;` inside `template for`.
constexpr int a_local_K() {
  int r = 0;
  template for (constexpr int I : {1, 2, 5}) {
    constexpr int K = I * 2;
    r += [](auto) { return K; }(0);
  }
  return r;
}

// Destructuring and iterating `template for` forms.
constexpr int a_destructuring_and_iterating() {
  static constexpr Pair p{3, 4};
  static constexpr int arr[2] = {5, 6};
  int r = 0;
  template for (constexpr int I : p)
    r += [](auto) { return I; }(0);
  template for (constexpr int I : arr)
    r += [](auto) { return I; }(0);
  return r;
}

// Nested generic lambdas.
constexpr int a_nested() {
  int r = 0;
  template for (constexpr int I : {1, 2, 5})
    r += [](auto) { return [](auto) { return I; }(0); }(0);
  return r;
}

// Explicit capture-default `[=]` and explicit capture `[I]` still work.
constexpr int a_explicit_capture() {
  int r = 0;
  template for (constexpr int I : {2, 3}) {
    r += [=](auto) { return I; }(0);
    r += [I](auto) { return I; }(0);
  }
  return r;
}

// `-> decltype(auto) { return I; }` deduces non-reference `const int`.
constexpr int a_decltype_auto() {
  int r = 0;
  template for (constexpr int I : {2, 3})
    r += [](auto) -> decltype(auto) { return I; }(0);
  return r;
}

// Scalar member of a `constexpr` struct expansion variable.
constexpr int a_member_scalar() {
  int r = 0;
  template for (constexpr S s : {S{3}, S{4}})
    r += [](auto) { return s.v; }(0);
  return r;
}

// Captureless generic lambda converts to a function pointer.
constexpr int a_fn_ptr() {
  int r = 0;
  template for (constexpr int I : {2, 3}) {
    int (*fp)(int) = [](auto) { return I; };
    r += fp(0);
  }
  return r;
}

static_assert(a_basic() == 5);
static_assert(a_multi() == 16);
static_assert(a_tmpl<int>() == 16);
static_assert(a_nongeneric() == 8);
static_assert(a_local_K() == 16);
static_assert(a_destructuring_and_iterating() == 18);
static_assert(a_nested() == 8);
static_assert(a_explicit_capture() == 10);
static_assert(a_decltype_auto() == 5);
static_assert(a_member_scalar() == 7);
static_assert(a_fn_ptr() == 5);

int main() {
  if (a_basic() != 5) return 1;
  if (a_multi() != 16) return 2;
  if (a_tmpl<int>() != 16) return 3;
  if (a_nongeneric() != 8) return 4;
  if (a_local_K() != 16) return 5;
  if (a_destructuring_and_iterating() != 18) return 6;
  if (a_nested() != 8) return 7;
  if (a_explicit_capture() != 10) return 8;
  if (a_decltype_auto() != 5) return 9;
  if (a_member_scalar() != 7) return 10;
  if (a_fn_ptr() != 5) return 11;
  return 0;
}
