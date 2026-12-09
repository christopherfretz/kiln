// [expr.const]/18-20, [expr.const.imm], [over.over], [temp.res.general]/6:
// a shared (reused pattern) expression inside a template instantiation that
// takes the address of an immediate function — including a constexpr function
// template specialization that escalates to immediate when marked referenced,
// or a consteval function template-id — must be diagnosed whether it appears
// at the root or as a non-root subexpression.
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ diag: 57:54 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 80:15 note "in instantiation of function template specialization 'use_root<int>' requested here"
//@ diag: 47:33 note "declared here"
//@ diag: 47:47 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 58:54 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 81:15 note "in instantiation of function template specialization 'use_decay<int>' requested here"
//@ diag: 59:64 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 82:15 note "in instantiation of function template specialization 'use_comma<int>' requested here"
//@ diag: 60:62 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 83:15 note "in instantiation of function template specialization 'use_comma_decay<int>' requested here"
//@ diag: 61:42 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 84:15 note "in instantiation of function template specialization 'use_arg<int>' requested here"
//@ diag: 62:61 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 85:15 note "in instantiation of function template specialization 'use_cond<int>' requested here"
//@ diag: 63:49 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 86:15 note "in instantiation of function template specialization 'use_void_cast<int>' requested here"
//@ diag: 64:80 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 87:15 note "in instantiation of function template specialization 'use_static_cast<int>' requested here"
//@ diag: 65:52 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 88:15 note "in instantiation of function template specialization 'use_init_list<int>' requested here"
//@ diag: 66:63 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 89:16 note "in instantiation of function template specialization 'use_return<int>' requested here"
//@ diag: 67:64 error "cannot take address of immediate function 'm<int>' outside of an immediate invocation"
//@ diag: 90:15 note "in instantiation of function template specialization 'use_member_comma<int>' requested here"
//@ diag: 68:62 error "cannot take address of immediate function 'sm<int>' outside of an immediate invocation"
//@ diag: 91:15 note "in instantiation of function template specialization 'use_static_member<int>' requested here"
//@ diag: 69:78 error "cannot take address of immediate function 'sm<int>' outside of an immediate invocation"
//@ diag: 92:15 note "in instantiation of function template specialization 'use_static_member_comma<int>' requested here"
//@ diag: 70:78 error "cannot take address of consteval function 'ce_t<int>' outside of an immediate invocation"
//@ diag: 93:15 note "in instantiation of function template specialization 'use_consteval_tid_comma<int>' requested here"
//@ diag: 71:50 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 94:15 note "in instantiation of function template specialization 'use_binary<int>' requested here"
//@ diag: 73:46 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 95:15 note "in instantiation of variable template specialization 'vt<int>' requested here"
//@ diag: 77:30 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 96:17 note "in instantiation of member function 'HasMemInit<int>::HasMemInit' requested here"
consteval int sq(int x) { return x * x; }
int g;
template<class T> constexpr int a(T) { return sq(g); }
template<class T> consteval int ce_t(T x) { return x; }
struct S {
  template<class T> constexpr int m(T) const { return sq(g); }
  template<class T> constexpr static int sm(T) { return sq(g); }
};
constexpr void noop() {}
void take(int (*)(int));
struct Holder { int (*p)(int); };

template<class P> void use_root() { int (*p)(int) = &a<int>; (void)p; }
template<class P> void use_decay() { int (*p)(int) = a<int>; (void)p; }
template<class P> void use_comma() { int (*p)(int) = (noop(), &a<int>); (void)p; }
template<class P> void use_comma_decay() { auto p = (noop(), a<int>); (void)p; }
template<class P> void use_arg() { take(&a<int>); }
template<class P> void use_cond() { int (*p)(int) = true ? &a<int> : nullptr; (void)p; }
template<class P> void use_void_cast() { (void)&a<int>; }
template<class P> void use_static_cast() { auto p = static_cast<int (*)(int)>(&a<int>); (void)p; }
template<class P> void use_init_list() { Holder h{&a<int>}; (void)h; }
template<class P> int (*use_return())(int) { return (noop(), &a<int>); }
template<class P> void use_member_comma() { auto p = (noop(), &S::m<int>); (void)p; }
template<class P> void use_static_member() { int (*p)(int) = S::sm<int>; (void)p; }
template<class P> void use_static_member_comma() { int (*p)(int) = (noop(), &S::sm<int>); (void)p; }
template<class P> void use_consteval_tid_comma() { int (*p)(int) = (noop(), &ce_t<int>); (void)p; }
template<class P> void use_binary() { bool b = (&a<int> != nullptr); (void)b; }

template<class P> int (*vt)(int) = (noop(), &a<int>);

template<class P> struct HasMemInit {
  int (*p)(int);
  HasMemInit() : p((noop(), &a<int>)) {}
};

template void use_root<int>();
template void use_decay<int>();
template void use_comma<int>();
template void use_comma_decay<int>();
template void use_arg<int>();
template void use_cond<int>();
template void use_void_cast<int>();
template void use_static_cast<int>();
template void use_init_list<int>();
template int (*use_return<int>())(int);
template void use_member_comma<int>();
template void use_static_member<int>();
template void use_static_member_comma<int>();
template void use_consteval_tid_comma<int>();
template void use_binary<int>();
auto use_vt = vt<int>;
HasMemInit<int> use_mem_init;
