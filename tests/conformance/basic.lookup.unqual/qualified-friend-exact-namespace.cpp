// [basic.lookup.unqual]/6 searches the named scope before the friend class.
// If it has no matching name, lookup resumes in the lexical scopes (WP-4025).
//@ expect: compile-ok
//@ std: c++23
//@ skip(clang): clang 19 and 22 skip the namespace scope in qualified friend declarators
namespace a::b {
  struct C {};
  int f(C&, int);
}
namespace z {
  struct C { friend int a::b::f(C&, int k); };
}
namespace other { struct C; }
namespace outer {
  struct C {};
  namespace inner { int g(other::C&); }
}
namespace other {
  struct C { friend int outer::inner::g(C&); };
}
