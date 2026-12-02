// [dcl.meaning.general]/3.5, [namespace.udecl]/11, [basic.scope.scope]/4:
// a block-scope function declaration's target scope is the innermost enclosing
// namespace; once instantiated, a function using-shadow in that namespace (or
// its inline namespaces) with a corresponding parameter-type-list conflicts
// regardless of return type, while differing parameter lists overload
// (WP-3927).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 32:38 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 33:16 note "in instantiation of function template specialization 'B1::f<int>' requested here"
//@ diag: 29:19 note "target of using declaration"
//@ diag: 31:12 note "using declaration"
//@ diag: 37:37 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 38:16 note "in instantiation of function template specialization 'B2::f<int>' requested here"
//@ diag: 29:19 note "target of using declaration"
//@ diag: 36:12 note "using declaration"
//@ diag: 42:37 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 43:16 note "in instantiation of function template specialization 'B3::f<int>' requested here"
//@ diag: 29:19 note "target of using declaration"
//@ diag: 41:12 note "using declaration"
//@ diag: 47:38 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 48:16 note "in instantiation of function template specialization 'B4::f<int>' requested here"
//@ diag: 29:19 note "target of using declaration"
//@ diag: 46:33 note "using declaration"
//@ diag: 53:38 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 54:16 note "in instantiation of function template specialization 'B5::f<A::S>' requested here"
//@ diag: 50:19 note "target of using declaration"
//@ diag: 52:12 note "using declaration"
namespace A { int u(int); struct S {}; }
namespace B1 {
  using A::u;
  template <class T> int f(T) { long u(T); return 0; }
  template int f<int>(int);
}
namespace B2 {
  using A::u;
  template <class T> int f(T) { int u(T); return 0; }
  template int f<int>(int);
}
namespace B3 {
  using A::u;
  template <class T> int f(T) { int u(int); return 0; }
  template int f<int>(int);
}
namespace B4 {
  inline namespace I { using A::u; }
  template <class T> int f(T) { long u(T); return 0; }
  template int f<int>(int);
}
namespace A { int operator+(S, S); }
namespace B5 {
  using A::operator+;
  template <class T> int f(T) { long operator+(T, T); return 0; }
  template int f<A::S>(A::S);
}

// Valid cases (no diagnostics):
namespace Ok1 {
  using A::u;
  // Overload with different parameter type.
  template <class T> int f(T) { int u(double); return 0; }
  template int f<int>(int);
  template <class T> int g(T) { long u(T); return 0; }
  template int g<char>(char);
  // Uninstantiated template with non-dependent block-scope declaration.
  template <class T> int h(T) { int u(int); return 0; }
  // Tag target does not conflict with a function declaration.
  using A::S;
  template <class T> int k(T) { int S(T); return 0; }
  template int k<int>(int);
}
namespace Ok2 {
  int u(int);
  using Ok2::u;
  // Same entity as the using target: valid redeclaration.
  template <class T> int f(T) { int u(T); return 0; }
  template int f<int>(int);
}
namespace Ok3 {
  using A::u;
  namespace Nested {
    // Enclosing namespace is Nested, not Ok3.
    template <class T> int f(T) { int u(T); return 0; }
    template int f<int>(int);
  }
}
