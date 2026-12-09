// [expr.const]/18, [class.mem]/10 (P2564): C++20 DR coverage for immediate
// escalation from default member initializers and default arguments. Matches
// clang 19 and clang 22 under `-std=c++20`. WP-4911.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 42:20 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 37:15 note "declared here"
//@ diag: 38:10 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 45:12 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 37:15 note "declared here"
//@ diag: 38:10 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 46:16 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 37:15 note "declared here"
//@ diag: 38:10 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 49:20 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 37:15 note "declared here"
//@ diag: 38:10 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 53:25 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 37:15 note "declared here"
//@ diag: 38:10 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 78:3 error "call to immediate function 'N::N' is not a constant expression"
//@ diag: 56:8 note "'N' is an immediate constructor because the default initializer of 'p' evaluates the address of an immediate function 'a<int>'"
//@ diag: 78:3 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 37:15 note "declared here"
//@ diag: 79:8 error "call to immediate function 'NDecay::NDecay' is not a constant expression"
//@ diag: 59:8 note "'NDecay' is an immediate constructor because the default initializer of 'p' evaluates the address of an immediate function 'a<int>'"
//@ diag: 79:8 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 37:15 note "declared here"
//@ diag: 80:19 error "call to immediate function 'ExplicitDefaulted::ExplicitDefaulted' is not a constant expression"
//@ diag: 64:13 note "'ExplicitDefaulted' is an immediate constructor because the default initializer of 'p' evaluates the address of an immediate function 'a<int>'"
//@ diag: 80:19 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 37:15 note "declared here"
consteval int sq(int x) { return x * x; }
int gv;
template <class T>
constexpr int a(T) {
  return sq(gv);
}

struct S {
  int (*p)(int) = &a<int>;
};
S s_empty{};
S s_brace{&a<int>};
S s_paren = S(&a<int>);

struct NonConstexpr {
  int (*p)(int) = &a<int>;
  NonConstexpr() {}
};

void f(int (*p)(int) = &a<int>);
void g() { f(); }

struct N {
  int (*p)(int) = &a<int>;
};
struct NDecay {
  int (*p)(int) = a<int>;
};
struct ExplicitDefaulted {
  int (*p)(int) = &a<int>;
  constexpr ExplicitDefaulted() = default;
};

// Valid in C++20: consteval context and overridden aggregate init.
struct NConstevalOnly {
  int (*p)(int) = &a<int>;
};
consteval void ok() {
  NConstevalOnly x;
  (void)x;
}
void h() { ok(); }
S s_null{nullptr};

N n;
NDecay n_decay;
ExplicitDefaulted ed;
