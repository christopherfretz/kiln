// [temp.friend]/1.2, [temp.deduct.decl]/2, [temp.func.order],
// [dcl.fct.default]/4 (WP-5992): a qualified friend function declaration
// whose type two templates match, neither of them more specialized, two
// templates of sibling inline namespaces, a template whose constraints the
// specialization does not satisfy, and a default argument on a friend that
// redeclares a specialization; in a class and in a class template. Not
// `strict-diags`: the notes differ from clang's in order (the ambiguous
// candidates, as for an explicit specialization), place and number.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 32:22 error "function template specialization 'ambiguous' ambiguously refers to more than one function template; explicitly specify template arguments to identify a particular function template"
//@ diag: 33:22 error "function template specialization 'sibling' ambiguously refers to more than one function template; explicitly specify template arguments to identify a particular function template"
//@ diag: 34:22 error "friend declaration of 'constrained' does not match any declaration in namespace 'acme'"
//@ diag: 35:22 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 41:22 error "friend declaration specifying a default argument must be a definition"
//@ diag: 38:22 error "function template specialization 'ambiguous' ambiguously refers to more than one function template; explicitly specify template arguments to identify a particular function template"
//@ diag: 39:22 error "function template specialization 'sibling' ambiguously refers to more than one function template; explicitly specify template arguments to identify a particular function template"
//@ diag: 40:22 error "friend declaration of 'constrained' does not match any declaration in namespace 'acme'"
namespace acme {
template <class T, class U> int ambiguous(T, U *);
template <class T, class U> int ambiguous(T *, U);
inline namespace v1 {
template <class T> int sibling(T &);
}
inline namespace v2 {
template <class T> int sibling(T &);
}
template <class T> requires (sizeof(T *) == 1) int constrained(T &);
template <class T> int def_arg(T &, int);
} // namespace acme
class S {
  friend int ::acme::ambiguous(S *, S *);
  friend int ::acme::sibling(S &);
  friend int ::acme::constrained(S &);
  friend int ::acme::def_arg(S &, int = 0);
};
template <class U> class D {
  friend int ::acme::ambiguous(D *, D *);
  friend int ::acme::sibling(D &);
  friend int ::acme::constrained(D &);
  friend int ::acme::def_arg(D &, int = 0);
};
template class D<int>;
