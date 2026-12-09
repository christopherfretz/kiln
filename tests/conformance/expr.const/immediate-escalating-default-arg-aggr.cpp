// [expr.const]/18, [class.mem]/10, [dcl.init.aggr]/5 (P2564): referencing an
// immediate function (either `consteval` or an escalated `constexpr` template
// specialization) in a default member initializer used by aggregate
// initialization (`S{}`, `S{1}`, `S(1)`), direct aggregate init (`S{&a<int>}`,
// `S(&a<int>)`), non-escalating user-declared constructors (`constexpr N() {}`,
// `N() {}`), or default function arguments is diagnosed outside an immediate
// function context; unused, overridden, or manifestly constant-evaluated uses
// remain valid. Matches clang 19 and clang 22. WP-4911.
//@ std: c++23
//@ expect: compile-fail
//@ strict-diags
//@ diag: 56:20 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 50:15 note "declared here"
//@ diag: 51:10 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 61:20 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 50:15 note "declared here"
//@ diag: 51:10 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 67:20 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 50:15 note "declared here"
//@ diag: 51:10 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 70:18 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 50:15 note "declared here"
//@ diag: 51:10 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 71:25 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 50:15 note "declared here"
//@ diag: 51:10 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 67:20 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 50:15 note "declared here"
//@ diag: 51:10 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 72:16 error "constexpr variable 'ce_aggr' must be initialized by a constant expression"
//@ diag: 72:16 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 50:15 note "declared here"
//@ diag: 76:20 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 50:15 note "declared here"
//@ diag: 51:10 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 76:20 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 50:15 note "declared here"
//@ diag: 51:10 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 82:34 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 50:15 note "declared here"
//@ diag: 51:10 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 82:34 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 50:15 note "declared here"
//@ diag: 51:10 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 83:44 error "cannot take address of consteval function 'sq' outside of an immediate invocation"
//@ diag: 47:15 note "declared here"
consteval int sq(int x) { return x * x; }
int gv;
template <class T>
constexpr int a(T) {
  return sq(gv);
}

// Non-escalating user-declared constructors diagnose directly at the NSDMI.
struct UserConstexprCtor {
  int (*p)(int) = &a<int>;
  constexpr UserConstexprCtor() {}
};

struct UserNonConstexprCtor {
  int (*p)(int) = &a<int>;
  UserNonConstexprCtor() {}
};

// Aggregate initialization using NSDMI vs passing `&a<int>` directly.
struct Aggr {
  int (*p)(int) = &a<int>;
};
Aggr aggr_empty{};
Aggr aggr_brace{&a<int>};
Aggr aggr_paren = Aggr(&a<int>);
constexpr Aggr ce_aggr{};

struct AggrPair {
  int x;
  int (*p)(int) = &a<int>;
};
AggrPair aggr_partial_brace{1};
AggrPair aggr_partial_paren(1);

// Default function arguments (escalated template and direct `consteval`).
void fn_default(int (*p)(int) = &a<int>);
void fn_default_consteval(int (*p)(int) = &sq);
void call_defaults() {
  fn_default();
  fn_default();
  fn_default_consteval();
}

// Valid cases (must produce zero diagnostics):
Aggr aggr_overridden{nullptr};
void unused_default(int (*p)(int) = &a<int>);
void call_overridden() { fn_default(nullptr); }

consteval void ok_aggr_consteval() {
  Aggr ok_a{};
  (void)ok_a;
}
void call_ok_consteval() { ok_aggr_consteval(); }

constexpr int discard_ptr(int (*p)(int) = &a<int>) { return 1; }
static_assert(discard_ptr() == 1);
