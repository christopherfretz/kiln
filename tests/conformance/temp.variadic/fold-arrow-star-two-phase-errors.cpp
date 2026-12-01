// [temp.variadic]/11, [temp.dep.candidate]/1, [over.match.oper]/3.2: a binary
// fold-expression over `->*` can produce an intermediate lvalue of class or
// enumeration type via the built-in `->*` on non-overloadable operands
// (`T*`, `X T::*`), so it must record the definition-context unqualified
// lookup set for `operator->*` (WP-3842). A non-ADL `operator->*` declared
// after the template must not be found by point-of-instantiation lookup.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 27:74 error "call to function 'operator->*' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 49:15 note "in instantiation of function template specialization 'lib::f<C, D, int>' requested here"
//@ diag: 43:5 note "'operator->*' should be declared prior to the call site or in the global namespace"
//@ diag: 29:47 error "call to function 'operator->*' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 50:15 note "in instantiation of function template specialization 'lib::rf<C, D, int, C>' requested here"
//@ diag: 44:5 note "'operator->*' should be declared prior to the call site or in the global namespace"
//@ diag: 31:44 error "call to function 'operator->*' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 51:15 note "in instantiation of function template specialization 'lib::cf<D, int>' requested here"
//@ diag: 43:5 note "'operator->*' should be declared prior to the call site or in the global namespace"
//@ diag: 34:19 error "call to function 'operator->*' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 52:23 note "in instantiation of function template specialization 'lib::Box<C>::f<D, int>' requested here"
//@ diag: 43:5 note "'operator->*' should be declared prior to the call site or in the global namespace"
//@ diag: 39:19 error "call to function 'operator->*' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 53:29 note "in instantiation of function template specialization 'lib::Box2<D, int>::f<C>' requested here"
//@ diag: 43:5 note "'operator->*' should be declared prior to the call site or in the global namespace"
struct D { int v; };
struct C { D d; int i; };
namespace lib {
template <class T, class... X> auto f(T* p, X T::*... m) { return (p ->* ... ->* m); }
template <class U, class X, class... Ts>
auto rf(X U::* m, Ts*... ps) { return (ps ->* ... ->* m); }
template <class... X>
auto cf(C* p, X C::*... m) { return (p ->* ... ->* m); }
template <class T> struct Box {
  template <class... X> static auto f(T* p, X T::*... m) {
    return (p ->* ... ->* m);
  }
};
template <class... X> struct Box2 {
  template <class T> static auto f(T* p, X T::*... m) {
    return (p ->* ... ->* m);
  }
};
// Declared after all templates, outside any associated namespace of `C` or `D`.
int operator->*(D&, int C::*);
int operator->*(int*, D&);
} // namespace lib
int use() {
  C c{};
  int i = 0;
  return lib::f(&c, &C::d, &C::i)
       + lib::rf(&C::d, &i, &c)
       + lib::cf(&c, &C::d, &C::i)
       + lib::Box<C>::f(&c, &C::d, &C::i)
       + lib::Box2<D, int>::f(&c, &C::d, &C::i);
}
