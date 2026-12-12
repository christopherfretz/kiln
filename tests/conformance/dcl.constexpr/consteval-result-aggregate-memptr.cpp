// [expr.const]/13-14 (C++23 pre-P4101R1): a constant expression's result may
// not be an aggregate, array, or union containing a pointer to member naming
// an immediate function. Inside a consteval body, non-constexpr locals and
// unions whose active member is not an immediate function pointer remain valid.
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 31:15 error "constexpr variable 'w' must be initialized by a constant expression"
//@ diag: 31:15 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 26:26 note "declared here"
//@ diag: 32:21 error "constexpr variable 'a' must be initialized by a constant expression"
//@ diag: 32:21 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 26:26 note "declared here"
//@ diag: 40:12 error "call to consteval function 'bad_w' is not a constant expression"
//@ diag: 40:12 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 26:26 note "declared here"
//@ diag: 41:12 error "call to consteval function 'bad_u' is not a constant expression"
//@ diag: 41:12 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 26:26 note "declared here"
//@ diag: 43:19 error "cannot take address of consteval function 'cm' outside of an immediate invocation"
//@ diag: 26:26 note "declared here"
//@ diag: 43:13 error "variable does not have a constant initializer"
//@ diag: 43:1 note "required by 'constinit' specifier here"
//@ diag: 43:13 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 26:26 note "declared here"
struct S { consteval int cm(int x) const { return x; } };
struct W { int(S::*p)(int) const; };
union U { int i; int(S::*p)(int) const; };

consteval int bad_locals() {
  constexpr W w{&S::cm};
  constexpr int(S::*a[1])(int) const = {&S::cm};
  S s{};
  return (s.*w.p)(1) + (s.*a[0])(2);
}

consteval W bad_w() { return {&S::cm}; }
consteval U bad_u() { return U{.p = &S::cm}; }
void runtime_calls() {
  auto w = bad_w(); (void)w;
  auto u = bad_u(); (void)u;
}
constinit W ci_w{&S::cm};

// Positive controls: non-constexpr local inside consteval, inactive union member.
consteval int ok_local() {
  W w{&S::cm};
  S s{};
  return (s.*w.p)(5);
}
static_assert(ok_local() == 5);
constexpr U ok_u{.i = 42};
static_assert(ok_u.i == 42);
