// [expr.const]/18-20, [expr.const.imm], [over.over]:
// a shared reference to an immediate function (escalated constexpr template
// specialization, consteval template-id, or class-template constexpr member)
// escalates every specialization of an enclosing immediate-escalating template
// (without mutating the shared pattern node), and is diagnosed in a
// non-escalating template instantiation.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 90:9 error "call to immediate function 'esc_root<int>' is not a constant expression"
//@ diag: 58:20 note "'esc_root<int>' is an immediate function because its body evaluates the address of an immediate function 'a<int>'"
//@ diag: 90:23 note "read of non-const variable 'g' is not allowed in a constant expression"
//@ diag: 48:5 note "declared here"
//@ diag: 91:9 error "call to immediate function 'esc_root<long>' is not a constant expression"
//@ diag: 58:20 note "'esc_root<long>' is an immediate function because its body evaluates the address of an immediate function 'a<int>'"
//@ diag: 91:24 note "read of non-const variable 'g' is not allowed in a constant expression"
//@ diag: 48:5 note "declared here"
//@ diag: 92:9 error "call to immediate function 'esc_comma<int>' is not a constant expression"
//@ diag: 63:29 note "'esc_comma<int>' is an immediate function because its body evaluates the address of an immediate function 'a<int>'"
//@ diag: 92:24 note "read of non-const variable 'g' is not allowed in a constant expression"
//@ diag: 48:5 note "declared here"
//@ diag: 93:9 error "call to immediate function 'esc_comma<long>' is not a constant expression"
//@ diag: 63:29 note "'esc_comma<long>' is an immediate function because its body evaluates the address of an immediate function 'a<int>'"
//@ diag: 93:25 note "read of non-const variable 'g' is not allowed in a constant expression"
//@ diag: 48:5 note "declared here"
//@ diag: 94:14 error "cannot take address of immediate function 'esc_comma<short>' outside of an immediate invocation"
//@ diag: 62:33 note "declared here"
//@ diag: 63:29 note "'esc_comma<short>' is an immediate function because its body evaluates the address of an immediate function 'a<int>'"
//@ diag: 96:9 error "call to immediate function 'esc_ce_tid<int>' is not a constant expression"
//@ diag: 68:29 note "'esc_ce_tid<int>' is an immediate function because its body evaluates the address of a consteval function 'ce_t<int>'"
//@ diag: 96:25 note "read of non-const variable 'g' is not allowed in a constant expression"
//@ diag: 48:5 note "declared here"
//@ diag: 97:9 error "call to immediate function 'esc_ce_tid<long>' is not a constant expression"
//@ diag: 68:29 note "'esc_ce_tid<long>' is an immediate function because its body evaluates the address of a consteval function 'ce_t<int>'"
//@ diag: 97:26 note "read of non-const variable 'g' is not allowed in a constant expression"
//@ diag: 48:5 note "declared here"
//@ diag: 98:9 error "call to immediate function"
//@ diag: 74:29 note "is an immediate function because its body evaluates the address of an immediate function 'a<int>'"
//@ diag: 98:12 note "read of non-const variable 'g' is not allowed in a constant expression"
//@ diag: 48:5 note "declared here"
//@ diag: 80:20 error "cannot take address of immediate function 'sm' outside of an immediate invocation"
//@ diag: 100:15 note "in instantiation of function template specialization 'use_class_members<int>' requested here"
//@ diag: 53:24 note "declared here"
//@ diag: 53:39 note "sm' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 81:35 error "cannot take address of immediate function 'mm' outside of an immediate invocation"
//@ diag: 54:17 note "declared here"
//@ diag: 54:38 note "mm' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
consteval int sq(int x) { return x * x; }
int g;
template<class T> constexpr int a(T) { return sq(g); }
template<class T> consteval int ce_t(T x) { return x; }
constexpr void noop() {}
template<class T> struct B {
  constexpr static int sm(T) { return sq(g + T{}); }
  constexpr int mm(T) const { return sq(g + T{}); }
};

template<class P> constexpr int esc_root(int x) {
  int (*p)(int) = &a<int>;
  (void)p;
  return x;
}
template<class P> constexpr int esc_comma(int x) {
  int (*p)(int) = (noop(), &a<int>);
  (void)p;
  return x;
}
template<class P> constexpr int esc_ce_tid(int x) {
  int (*p)(int) = (noop(), &ce_t<int>);
  (void)p;
  return x;
}

auto gl = [](auto x) {
  int (*p)(int) = (noop(), &a<int>);
  (void)p;
  return x;
};

template<class P> void use_class_members() {
  int (*p)(int) = &B<int>::sm;
  int (B<int>::*pm)(int) const = &B<int>::mm;
  (void)p;
  (void)pm;
}

void run() {
  static_assert(esc_root<int>(1) == 1);
  static_assert(esc_comma<int>(2) == 2);
  static_assert(esc_ce_tid<int>(3) == 3);
  (void)esc_root<int>(g);
  (void)esc_root<long>(g);
  (void)esc_comma<int>(g);
  (void)esc_comma<long>(g);
  auto fn = &esc_comma<short>;
  (void)fn;
  (void)esc_ce_tid<int>(g);
  (void)esc_ce_tid<long>(g);
  (void)gl(g);
}
template void use_class_members<int>();
