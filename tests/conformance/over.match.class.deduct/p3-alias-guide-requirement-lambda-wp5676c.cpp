// [over.match.class.deduct]/3: a requires-expression with a
// lambda-expression in the argument of an alias template, after a
// requirement that names `T`. A guide cannot substitute such an expression
// whole yet (WP-6139), so the deduced type keeps it and kiln says so. Every
// program here is valid.
//@ std: c++20
//@ expect: compile-fail
//@ skip(clang): clang accepts the program (clang 19 not every line), with another value than the written `A<Z>` in some
//@ diag: 31:10 error "kiln: internal error: class template argument deduction through 'Trailing' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 32:11 error "kiln: internal error: class template argument deduction through 'Parameter' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 33:6 error "kiln: internal error: class template argument deduction through 'Auto' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 34:10 error "kiln: internal error: class template argument deduction through 'Template' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 35:6 error "kiln: internal error: class template argument deduction through 'Head' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 36:9 error "kiln: internal error: class template argument deduction through 'Compare' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 37:8 error "kiln: internal error: class template argument deduction through 'Sizeof' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 38:6 error "kiln: internal error: class template argument deduction through 'Call' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 39:8 error "kiln: internal error: class template argument deduction through 'Nested' meets a requires-expression that waits for template arguments (not implemented)"
struct Z { char c[2]; };
template <class T, bool B> struct G { G(T) {} static constexpr bool v = B; };
#define ALIAS(name, ...) \
  template <class T> using name = G<T, requires { requires 1 < sizeof(T *); __VA_ARGS__ }>
ALIAS(Trailing, []() requires(sizeof(T) == 2) {}(););
ALIAS(Parameter, [](int) requires(sizeof(T) == 2) {}(1););
ALIAS(Auto, [](auto) requires(sizeof(T) == 2) {}(1););
ALIAS(Template, []<class W>(W) requires(sizeof(T) == 2) {}(1););
ALIAS(Head, []<class W> requires(sizeof(T) == 2) (W) {}(1););
ALIAS(Compare, []<class W>(W) requires(sizeof(W) == sizeof(T)) {}((short)1););
ALIAS(Sizeof, requires sizeof([](auto) -> T { return T{}; }(1)) == 2;);
ALIAS(Call, requires [] { return sizeof(T) == 2; }(););
ALIAS(Nested, requires requires { []() requires(sizeof(T) == 2) {}(); };);
Trailing trailing(Z{});
Parameter parameter(Z{});
Auto auto_(Z{});
Template template_(Z{});
Head head(Z{});
Compare compare(Z{});
Sizeof sizeof_(Z{});
Call call(Z{});
Nested nested(Z{});
