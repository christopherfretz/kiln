// [dcl.meaning.general]/3 and [basic.scope.scope]/7: the prior declaration
// must belong to the nominated namespace or its inline namespace set.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 36:14 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 26:8 note "target of using declaration"
//@ diag: 35:34 note "using declaration"
//@ diag: 40:16 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 27:8 note "target of using declaration"
//@ diag: 38:36 note "using declaration"
//@ diag: 43:34 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 28:26 note "target of using declaration"
//@ diag: 42:36 note "using declaration"
//@ diag: 47:13 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 29:8 note "target of using declaration"
//@ diag: 45:55 note "using declaration"
//@ diag: 50:14 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 30:8 note "target of using declaration"
//@ diag: 49:34 note "using declaration"
//@ diag: 53:16 error "out-of-line definition of 'mismatch' does not match any declaration in namespace 'Mismatch'"
//@ diag: 59:15 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 32:8 note "target of using declaration"
//@ diag: 56:17 note "using declaration"

namespace Source {
  void plain();
  void overloaded(int);
  template<class T> void generic(T);
  void nested();
  void repeated();
  void mismatch(int);
  void external();
}

namespace Direct { using Source::plain; }
void Direct::plain() {}

namespace Overload { using Source::overloaded; void overloaded(double); }
void Overload::overloaded(double) {}
void Overload::overloaded(int) {}

namespace Template { using Source::generic; }
template<class T> void Template::generic(T) {}

namespace Inline { inline namespace I { using Source::nested; } }
namespace Alias = Inline;
void Alias::nested() {}

namespace Redecl { using Source::repeated; }
void Redecl::repeated();

namespace Mismatch { using Source::mismatch; }
void Mismatch::mismatch(double) {}

namespace Ordered {
  using Source::external;
  inline namespace I { void external(); }
}
void Ordered::external() {}
