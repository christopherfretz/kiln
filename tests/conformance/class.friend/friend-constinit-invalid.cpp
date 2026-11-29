// [dcl.constinit]/1: `constinit` can only be used in variable declarations,
// never on friend functions, special members, or template specializations
// (and `struct cannot be marked constinit` on a friend class; WP-3732).
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ diag: 15:10 error "constinit can only be used in variable declarations"
//@ diag: 16:10 error "constinit can only be used in variable declarations"
//@ diag: 17:10 error "constinit can only be used in variable declarations"
//@ diag: 18:10 error "struct cannot be marked constinit"

struct A { A(); };
template <class U> void g(U);
struct S {
  friend constinit void f();
  friend constinit A::A();
  friend constinit void g<int>(int);
  friend constinit struct C;
};
