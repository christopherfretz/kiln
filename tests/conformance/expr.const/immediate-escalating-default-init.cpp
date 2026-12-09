// [expr.const]/18, [class.mem]/10 (P2564): referencing an immediate function
// (either `consteval` or an escalated `constexpr` template specialization) in
// a default member initializer escalates an immediate-escalating constructor
// (implicit default, explicitly defaulted, or class-template constructor) to
// immediate, covering `&a<int>`, function-to-pointer decay `a<int>`, reference
// binding, member-function pointer, direct `consteval`, nested default
// argument, base class, nested member, `constexpr`/`constinit` variables, and
// valid `consteval`/unused/overridden/unevaluated contexts. Matches clang 19
// and clang 22. WP-4911.
//@ std: c++23
//@ expect: compile-fail
//@ strict-diags
//@ diag: 178:31 error "constexpr variable 'ce_n' must be initialized by a constant expression"
//@ diag: 178:31 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 80:15 note "declared here"
//@ diag: 178:31 error "call to immediate function 'N::N' is not a constant expression"
//@ diag: 90:8 note "'N' is an immediate constructor because the default initializer of 'p' evaluates the address of an immediate function 'a<int>'"
//@ diag: 178:31 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 80:15 note "declared here"
//@ diag: 179:38 error "variable does not have a constant initializer"
//@ diag: 179:26 note "required by 'constinit' specifier here"
//@ diag: 179:38 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 80:15 note "declared here"
//@ diag: 179:38 error "call to immediate function 'N::N' is not a constant expression"
//@ diag: 90:8 note "'N' is an immediate constructor because the default initializer of 'p' evaluates the address of an immediate function 'a<int>'"
//@ diag: 179:38 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 80:15 note "declared here"
//@ diag: 181:10 error "call to immediate function 'NDecay::NDecay' is not a constant expression"
//@ diag: 93:8 note "'NDecay' is an immediate constructor because the default initializer of 'p' evaluates the address of an immediate function 'a<int>'"
//@ diag: 181:10 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 80:15 note "declared here"
//@ diag: 182:8 error "call to immediate function 'NRef::NRef' is not a constant expression"
//@ diag: 96:8 note "'NRef' is an immediate constructor because the default initializer of 'r' evaluates the address of an immediate function 'a<int>'"
//@ diag: 182:8 note "reference to a consteval declaration is not a constant expression"
//@ diag: 80:15 note "declared here"
//@ diag: 183:11 error "call to immediate function 'NMemPtr::NMemPtr' is not a constant expression"
//@ diag: 99:8 note "'NMemPtr' is an immediate constructor because the default initializer of 'p' evaluates the address of an immediate function 'm<int>'"
//@ diag: 183:11 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 85:17 note "declared here"
//@ diag: 184:19 error "call to immediate function 'DirectConsteval::DirectConsteval' is not a constant expression"
//@ diag: 102:8 note "'DirectConsteval' is an immediate constructor because the default initializer of 'p' evaluates the address of a consteval function 'sq'"
//@ diag: 184:19 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 77:15 note "declared here"
//@ diag: 185:30 error "call to immediate function 'ExplicitDefaultedConstexpr::ExplicitDefaultedConstexpr' is not a constant expression"
//@ diag: 107:13 note "'ExplicitDefaultedConstexpr' is an immediate constructor because the default initializer of 'p' evaluates the address of an immediate function 'a<int>'"
//@ diag: 185:30 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 80:15 note "declared here"
//@ diag: 186:21 error "call to immediate function 'ExplicitDefaulted::ExplicitDefaulted' is not a constant expression"
//@ diag: 111:3 note "'ExplicitDefaulted' is an immediate constructor because the default initializer of 'p' evaluates the address of an immediate function 'a<int>'"
//@ diag: 186:21 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 80:15 note "declared here"
//@ diag: 187:11 error "call to immediate function 'TN<int>::TN' is not a constant expression"
//@ diag: 114:8 note "'TN' is an immediate constructor because the default initializer of 'p' evaluates the address of an immediate function 'a<int>'"
//@ diag: 187:11 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 80:15 note "declared here"
//@ diag: 188:19 error "call to immediate function 'TNUserCtor<int>::TNUserCtor' is not a constant expression"
//@ diag: 120:13 note "'TNUserCtor' is an immediate constructor because the default initializer of 'p' evaluates the address of an immediate function 'a<int>'"
//@ diag: 188:19 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 80:15 note "declared here"
//@ diag: 189:18 error "call to immediate function 'WithDefaultArg::WithDefaultArg' is not a constant expression"
//@ diag: 124:8 note "'WithDefaultArg' is an immediate constructor because the default initializer of 'x' evaluates the address of an immediate function 'a<int>'"
//@ diag: 125:19 note "read of non-const variable 'gv' is not allowed in a constant expression"
//@ diag: 189:18 note "in call to 'WithDefaultArg()'"
//@ diag: 78:5 note "declared here"
//@ diag: 190:11 error "call to immediate function 'Derived::Derived' is not a constant expression"
//@ diag: 130:8 note "'Derived' is an immediate constructor because its body contains a call to an immediate constructor 'Base' and that call is not a constant expression"
//@ diag: 190:11 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 80:15 note "declared here"
//@ diag: 191:9 error "call to immediate function 'Outer::Outer' is not a constant expression"
//@ diag: 131:8 note "'Outer' is an immediate constructor because the default initializer of 'b' contains a call to an immediate constructor 'Base' and that call is not a constant expression"
//@ diag: 191:9 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 80:15 note "declared here"
//@ diag: 193:3 error "call to immediate function 'N::N' is not a constant expression"
//@ diag: 90:8 note "'N' is an immediate constructor because the default initializer of 'p' evaluates the address of an immediate function 'a<int>'"
//@ diag: 193:3 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 80:15 note "declared here"
consteval int sq(int x) { return x * x; }
int gv;
template <class T>
constexpr int a(T) {
  return sq(gv);
}
struct Host {
  template <class T>
  constexpr int m(T) {
    return sq(gv);
  }
};

struct N {
  int (*p)(int) = &a<int>;
};
struct NDecay {
  int (*p)(int) = a<int>;
};
struct NRef {
  int (&r)(int) = a<int>;
};
struct NMemPtr {
  int (Host::*p)(int) = &Host::m<int>;
};
struct DirectConsteval {
  int (*p)(int) = &sq;
};
struct ExplicitDefaultedConstexpr {
  int (*p)(int) = &a<int>;
  constexpr ExplicitDefaultedConstexpr() = default;
};
struct ExplicitDefaulted {
  int (*p)(int) = &a<int>;
  ExplicitDefaulted() = default;
};
template <class U>
struct TN {
  int (*p)(int) = &a<U>;
};
template <class U>
struct TNUserCtor {
  int (*p)(int) = &a<U>;
  constexpr TNUserCtor() {}
};

constexpr int use_ptr(int y, int (*p)(int) = &a<int>) { return y; }
struct WithDefaultArg {
  int x = use_ptr(gv);
};
struct Base {
  int (*p)(int) = &a<int>;
};
struct Derived : Base {};
struct Outer {
  Base b;
};

// Valid cases (must produce zero diagnostics):
struct Unused {
  int (*p)(int) = &a<int>;
};
struct UnusedConsteval {
  int (*p)(int) = &sq;
};
struct OverriddenCtor {
  int (*p)(int) = &a<int>;
  constexpr OverriddenCtor() : p(nullptr) {}
};
OverriddenCtor overridden_ctor;

struct NConstevalOnly {
  int (*p)(int) = &a<int>;
};
consteval void ok_in_consteval() {
  NConstevalOnly ok_n;
  (void)ok_n;
}
void call_ok_consteval() { ok_in_consteval(); }

consteval int take_ptr(int (*p)(int)) { return p ? 42 : 0; }
struct InsideImmediateCall {
  int x = take_ptr(&a<int>);
};
InsideImmediateCall inside_imm;

consteval int ok_local_call() {
  struct Local {
    int x = sq(3);
  };
  Local l;
  return l.x;
}
int local_call_res = ok_local_call();

struct UnevaluatedSizeof {
  unsigned long n = sizeof(&a<int>);
};
UnevaluatedSizeof uneval_sizeof;

// Default-initialized objects invoking escalated immediate constructors.
void check_ce() { constexpr N ce_n; }
void check_ci() { static constinit N ci_n; }
void check_vars() {
  NDecay n_decay;
  NRef n_ref;
  NMemPtr n_memptr;
  DirectConsteval dc;
  ExplicitDefaultedConstexpr edc;
  ExplicitDefaulted ed;
  TN<int> tn;
  TNUserCtor<int> tn_user;
  WithDefaultArg wda;
  Derived derived;
  Outer outer;
}
N n;
