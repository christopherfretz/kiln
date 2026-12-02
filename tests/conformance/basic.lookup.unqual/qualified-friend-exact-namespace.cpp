// [basic.lookup.unqual]/6 searches the named scope before the friend class
// even when the qualifier names its enclosing namespace (WP-4025).
//@ expect: compile-ok
//@ std: c++23
//@ xfail(kiln): WP-4025, the enclosing qualifier is skipped
//@ skip(clang): clang 19 and 22 skip the namespace scope in qualified friend declarators
namespace a::b {
  struct C {};
  int f(C&, int);
}
namespace z {
  struct C { friend int a::b::f(C&, int k); };
}
namespace enclosing {
  using D = double;
  int g(D&);
  struct Host {
    using D = int;
    friend int enclosing::g(D&);
  };
}
