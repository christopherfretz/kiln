// WP-4593: qualify a function template-id before matching the signature.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ requires: clang>=22
//@ diag: 21:27 error "reference to 'f' is ambiguous" dup(clang)
//@ diag: 18:25 note "candidate found by name lookup is 'ClassCase::f'"
//@ diag: 19:49 note "candidate found by name lookup is 'ClassCase::I::f'"
//@ diag: 21:41 error "unknown type name 'UnknownType'"
//@ diag: 27:27 error "reference to 'g' is ambiguous" dup(clang)
//@ diag: 24:25 note "candidate found by name lookup is 'AliasCase::g'"
//@ diag: 25:42 note "candidate found by name lookup is 'AliasCase::I::g'"
//@ diag: 33:29 error "reference to 'h' is ambiguous" dup(clang)
//@ diag: 30:28 note "candidate found by name lookup is 'ReverseCase::h'"
//@ diag: 31:46 note "candidate found by name lookup is 'ReverseCase::I::h'"

namespace ClassCase {
  template<class T> int f(T);
  inline namespace I { template<class T> struct f; }
}
template<> int ClassCase::f<int>(int) { UnknownType body; return 1; }

namespace AliasCase {
  template<class T> int g(T);
  inline namespace I { template<class T> using g = T; }
}
template<> int AliasCase::g<int>(int);

namespace ReverseCase {
  template<class T> struct h;
  inline namespace I { template<class T> int h(T); }
}
template<> int ReverseCase::h<int>(int) { return 1; }
