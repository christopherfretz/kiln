// [basic.lookup.unqual]/6 searches the named scope before the lexical scopes (WP-4025).
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 14:31 error "friend declaration of 'f' does not match any declaration in namespace 'a::b'"
//@ diag: 10:9 note "candidate function has type mismatch at 1st parameter (expected 'C &' (aka 'z::C &') but has 'C &' (aka 'a::C &'))"
namespace a {
  struct C {};
  namespace b {
    int f(C&, int);
  }
}
namespace z {
  struct C { friend int a::b::f(C&, int k); };
}
