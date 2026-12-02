// [basic.lookup.unqual]/6 searches the named scope before the lexical scopes (WP-4025).
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ xfail(kiln): WP-4025, lookup adds the qualifier's enclosing and inline namespaces
//@ diag: 17:31 error "friend declaration of 'f' does not match any declaration in namespace 'a::b'"
//@ diag: 13:9 note "candidate function has type mismatch at 1st parameter (expected 'C &' (aka 'z::C &') but has 'C &' (aka 'a::C &'))"
//@ diag: 23:43 error "friend declaration of 'f' does not match any declaration in namespace 'm::b'"
//@ diag: 21:7 note "candidate function has type mismatch at 1st parameter (expected 'C &' (aka 'w::C &') but has 'C &' (aka 'm::b::C &'))"
namespace a {
  struct C {};
  namespace b {
    int f(C&, int);
  }
}
namespace z {
  struct C { friend int a::b::f(C&, int k); };
}
namespace m::b {
  inline namespace i { struct C {}; }
  int f(C&, int);
}
namespace w { struct C { friend int m::b::f(C&, int k); }; }
