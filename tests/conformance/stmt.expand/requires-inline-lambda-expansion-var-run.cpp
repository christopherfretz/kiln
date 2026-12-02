// [stmt.expand], [expr.prim.req], [temp.constr.atomic]: a constrained lambda
// written directly inside a `requires { ... }` expression in a `template for`
// body resolves the enclosing expansion variable `I` and iteration locals `K`
// in both non-template and template functions, at compile time and run time
// (WP-4010).
//@ expect: run
//@ std: c++26
//@ skip(clang): clang 22 does not implement expansion statements

template <class T, class U>
concept same_as = __is_same(T, U);

// Basic repro in a non-template function.
constexpr int g_basic() {
  int r = 0;
  template for (constexpr int I : {3})
    r += requires { [](auto) requires (I == 3) { return 0; }(0); };
  return r;
}

// Multiple iterations in a non-template function, weighting by `I`.
constexpr int g_multi() {
  int r = 0;
  template for (constexpr int I : {1, 2, 3})
    r += I * requires { [](auto) requires (I == 3) { return 0; }(0); };
  return r;
}

// Function template with NTTP combined with expansion variable `I`.
template <int X>
constexpr int tmpl_multi() {
  int r = 0;
  template for (constexpr int I : {1, 2, 3})
    r += I * requires { [](auto) requires (I == X) { return 0; }(0); };
  return r;
}

// Requires-expression with parameters.
constexpr int g_req_params() {
  int r = 0;
  template for (constexpr int I : {1, 3})
    r += requires (int x) { [](auto y) requires (I == 3) { return y; }(x); };
  return r;
}

template <class T>
constexpr int tmpl_req_params() {
  int r = 0;
  template for (constexpr int I : {1, 4})
    r += requires (T x) { [](auto y) requires (sizeof(y) == I) { return y; }(x); };
  return r;
}

// Nested `template for` referencing both `I` and `J`.
constexpr int g_nested_expand() {
  int r = 0;
  template for (constexpr int I : {1, 2})
    template for (constexpr int J : {2, 3})
      r += requires { [](auto) requires (I + J == 4) { return 0; }(0); };
  return r;
}

template <int Target>
constexpr int tmpl_nested_expand() {
  int r = 0;
  template for (constexpr int I : {1, 2})
    template for (constexpr int J : {2, 3})
      r += requires { [](auto) requires (I + J == Target) { return 0; }(0); };
  return r;
}

// Template-head `requires`-clause (`[]<class T> requires (...) (T)`).
constexpr int g_template_head_req() {
  int r = 0;
  template for (constexpr int I : {1, 3})
    r += requires { []<class T> requires (I == 3) (T) { return 0; }(0); };
  return r;
}

template <int X>
constexpr int tmpl_template_head_req() {
  int r = 0;
  template for (constexpr int I : {1, 3})
    r += requires { []<class T> requires (I == X) (T) { return 0; }(0); };
  return r;
}

// Local iteration `constexpr int K = I;` referenced in an inline lambda.
constexpr int g_iter_local_K() {
  int r = 0;
  template for (constexpr int I : {1, 3}) {
    constexpr int K = I * 10;
    r += requires { [](auto) requires (K == 30) { return 0; }(0); };
  }
  return r;
}

// Unsatisfied case must still evaluate to `false`.
constexpr int g_unsatisfied() {
  int r = 0;
  template for (constexpr int I : {1, 2, 3})
    r += requires { [](auto) requires (I == 99) { return 0; }(0); };
  return r;
}

// Compound requirement with return-type constraint.
constexpr int g_compound_req() {
  int r = 0;
  template for (constexpr int I : {1, 3})
    r += requires { { [](auto) requires (I == 3) { return 0; }(0) } -> same_as<int>; };
  return r;
}

// Non-generic lambda inside `requires { ... }`.
constexpr int g_nongeneric_inline() {
  int r = 0;
  template for (constexpr int I : {1, 3})
    r += requires { []() requires (I == 3) { return 0; }(); };
  return r;
}

// Nested lambda inside `requires { ... }`.
constexpr int g_nested_lambda_in_req() {
  int r = 0;
  template for (constexpr int I : {1, 3})
    r += requires {
      [](auto) -> int requires (I == 3) {
        return [](auto) requires (I == 3) { return 0; }(0);
      }(0);
    };
  return r;
}

// Nested `requires { requires requires { ... }; }`.
constexpr int g_nested_requires() {
  int r = 0;
  template for (constexpr int I : {1, 3})
    r += requires { requires requires { [](auto) requires (I == 3) { return 0; }(0); }; };
  return r;
}

// Function template parameter referenced together with expansion variable `I`.
template <class T>
constexpr int tmpl_enclosing_param(T x) {
  int r = 0;
  template for (constexpr int I : {1, 4})
    r += requires { [](auto) requires (sizeof(x) == I) { return 0; }(0); };
  return r;
}

// Returned lambda whose body contains a `requires` with an inline lambda.
constexpr auto g_return_lambda_with_req() {
  template for (constexpr int I : {1, 3}) {
    if constexpr (I == 3)
      return [](int v) {
        return requires { [](auto y) requires (I == 3 && sizeof(y) == 4) { return y; }(v); };
      };
  }
}

static_assert(g_basic() == 1);
static_assert(g_multi() == 3);
static_assert(tmpl_multi<3>() == 3);
static_assert(tmpl_multi<2>() == 2);
static_assert(tmpl_multi<99>() == 0);
static_assert(g_req_params() == 1);
static_assert(tmpl_req_params<int>() == 1);
static_assert(tmpl_req_params<char>() == 1);
static_assert(tmpl_req_params<long long>() == 0);
static_assert(g_nested_expand() == 2);
static_assert(tmpl_nested_expand<4>() == 2);
static_assert(tmpl_nested_expand<5>() == 1);
static_assert(g_template_head_req() == 1);
static_assert(tmpl_template_head_req<3>() == 1);
static_assert(g_iter_local_K() == 1);
static_assert(g_unsatisfied() == 0);
static_assert(g_compound_req() == 1);
static_assert(g_nongeneric_inline() == 1);
static_assert(g_nested_lambda_in_req() == 1);
static_assert(g_nested_requires() == 1);
static_assert(tmpl_enclosing_param(0) == 1);
static_assert(tmpl_enclosing_param('a') == 1);
static_assert(tmpl_enclosing_param(0LL) == 0);
static_assert(g_return_lambda_with_req()(0) == 1);

int main() {
  if (g_basic() != 1) return 1;
  if (g_multi() != 3) return 2;
  if (tmpl_multi<3>() != 3) return 3;
  if (tmpl_multi<2>() != 2) return 4;
  if (tmpl_multi<99>() != 0) return 5;
  if (g_req_params() != 1) return 6;
  if (tmpl_req_params<int>() != 1) return 7;
  if (tmpl_req_params<char>() != 1) return 8;
  if (tmpl_req_params<long long>() != 0) return 9;
  if (g_nested_expand() != 2) return 10;
  if (tmpl_nested_expand<4>() != 2) return 11;
  if (tmpl_nested_expand<5>() != 1) return 12;
  if (g_template_head_req() != 1) return 13;
  if (tmpl_template_head_req<3>() != 1) return 14;
  if (g_iter_local_K() != 1) return 15;
  if (g_unsatisfied() != 0) return 16;
  if (g_compound_req() != 1) return 17;
  if (g_nongeneric_inline() != 1) return 18;
  if (g_nested_lambda_in_req() != 1) return 19;
  if (g_nested_requires() != 1) return 20;
  if (tmpl_enclosing_param(0) != 1) return 21;
  if (tmpl_enclosing_param('a') != 1) return 22;
  if (tmpl_enclosing_param(0LL) != 0) return 23;
  if (g_return_lambda_with_req()(0) != 1) return 24;
  return 0;
}
