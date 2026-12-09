// [expr.const]/18, [class.mem]/10 (P2564): escalating a `constexpr` function
// template via a default argument or aggregate NSDMI, a written mem-initializer
// in a class template constructor, and forward-declared `constexpr` templates
// defined after the NSDMI or default argument. Clang 22 implements all of
// these; clang 19 misses escalation in the caller or defers forward-declared
// instantiation differently. WP-4911.
//@ requires: clang>=22
//@ std: c++23
//@ expect: compile-fail
//@ strict-diags
//@ diag: 47:25 error "call to immediate function 'caller_def<int>' is not a constant expression"
//@ diag: 42:47 note "'caller_def<int>' is an immediate function because its body evaluates the address of an immediate function 'a<int>'"
//@ diag: 47:41 note "read of non-const variable 'gv' is not allowed in a constant expression"
//@ diag: 35:5 note "declared here"
//@ diag: 58:26 error "call to immediate function 'caller_aggr<int>' is not a constant expression"
//@ diag: 51:20 note "'caller_aggr<int>' is an immediate function because its body evaluates the address of an immediate function 'a<int>'"
//@ diag: 58:43 note "read of non-const variable 'gv' is not allowed in a constant expression"
//@ diag: 35:5 note "declared here"
//@ diag: 66:18 error "call to immediate function 'WrittenInit<int>::WrittenInit' is not a constant expression"
//@ diag: 64:13 note "'WrittenInit' is an immediate constructor because the initializer of 'p' evaluates the address of an immediate function 'a<int>'"
//@ diag: 66:18 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 37:15 note "declared here"
//@ diag: 79:6 error "call to immediate function 'FwdN::FwdN' is not a constant expression"
//@ diag: 71:8 note "'FwdN' is an immediate constructor because the default initializer of 'p' evaluates the address of an immediate function 'later<int>'"
//@ diag: 79:6 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 76:15 note "declared here"
//@ diag: 74:30 error "cannot take address of immediate function 'later<int>' outside of an immediate invocation"
//@ diag: 76:15 note "declared here"
//@ diag: 77:10 note "'later<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 93:18 error "call to immediate function 'FirstInConsteval::FirstInConsteval' is not a constant expression"
//@ diag: 85:8 note "'FirstInConsteval' is an immediate constructor because the default initializer of 'p' evaluates the address of an immediate function 'a<int>'"
//@ diag: 93:18 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 37:15 note "declared here"
consteval int sq(int x) { return x * x; }
int gv;
template <class T>
constexpr int a(T) {
  return sq(gv);
}

// Escalating function template via default argument.
constexpr void with_def(int, int (*p)(int) = &a<int>) {}
template <class T>
constexpr void caller_def(int x) {
  with_def(x);
}
void use_caller_def() { caller_def<int>(gv); }

// Escalating function template via aggregate NSDMI.
struct Aggr {
  int (*p)(int) = &a<int>;
};
template <class T>
constexpr void caller_aggr(int) {
  Aggr s{};
  (void)s;
}
void use_caller_aggr() { caller_aggr<int>(gv); }

// Written mem-initializer in a class template `constexpr` constructor.
template <class U>
struct WrittenInit {
  int (*p)(int);
  constexpr WrittenInit() : p(&a<U>) {}
};
WrittenInit<int> wi;

// Forward-declared `constexpr` template defined after NSDMI / default arg.
template <class T>
constexpr int later(T);
struct FwdN {
  int (*p)(int) = &later<int>;
};
void fwd_fn(int (*p)(int) = &later<int>);
template <class T>
constexpr int later(T) {
  return sq(gv);
}
FwdN fwd_n;
void use_fwd_fn() { fwd_fn(); }

// First instantiating the implicit constructor inside a `consteval` function
// must still escalate it for later non-consteval uses (clang 22; clang 19
// failed to escalate the constructor when first defined in `consteval`).
struct FirstInConsteval {
  int (*p)(int) = &a<int>;
};
consteval void use_first_in_consteval() {
  FirstInConsteval ok;
  (void)ok;
}
void call_first_in_consteval() { use_first_in_consteval(); }
FirstInConsteval fic_bad;
