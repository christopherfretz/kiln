// WP-4594
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ requires: clang>=22
//@ diag: 17:26 error "reference to 'X' is ambiguous" dup(clang)
//@ diag: 14:25 note "candidate found by name lookup is 'VarAlias::X'"
//@ diag: 15:42 note "candidate found by name lookup is 'VarAlias::I::X'"
//@ diag: 24:26 error "reference to 'Y' is ambiguous" dup(clang)
//@ diag: 21:25 note "candidate found by name lookup is 'VarUsing::Y'"
//@ diag: 22:38 note "candidate found by name lookup is 'VarUsing::I::Y'"

namespace VarAlias {
  template<class T> int X;
  inline namespace I { template<class T> using X = T; }
}
template<> int VarAlias::X<int> = 0;

namespace Source { template<class T> using Y = T; }
namespace VarUsing {
  template<class T> int Y;
  inline namespace I { using Source::Y; }
}
template<> int VarUsing::Y<int> = 0;
