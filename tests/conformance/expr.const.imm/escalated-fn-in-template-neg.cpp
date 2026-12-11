// [expr.const.const]/1-3, [expr.const.imm]/2-3 (P4101R1): a `constexpr`
// variable inside a template definition initialized with the address of an
// immediate-escalating specialization must instantiate that specialization
// during constant evaluation so `is_immediate_var` sees its escalated status
// and rejects run-time uses upon instantiation.
//@ expect: compile-fail
//@ args: -freflection
//@ skip(clang): clang 19/22 do not implement P4101R1
//@ strict-diags
//@ diag: 17:67 error "consteval-only value outside an immediate function context"
//@ diag: 18:15 note "in instantiation of function template specialization 'h<int>' requested here"

consteval int sq(int x) { return x * x; }
int g;
template<class T> constexpr int a(T) { return sq(g); }

template<class T> void h() { constexpr auto p = &a<int>; auto q = p; (void)q; }
template void h<int>();
