// [temp.names]/5, [dcl.meaning.general]/2: class-scope extra/member
// qualification errors and non-enclosing namespace errors return before
// -Wtemplate-in-declaration-name, while template-id specializations whose
// scope check is deferred still emit -Wtemplate-in-declaration-name before
// the specialization scope error.
//@ verify

namespace ScopeA {
template <class T>
void f(T);
template <class T>
struct X;
template <class T>
struct Outer {
  template <class U>
  struct Inner {
    struct Sub;
    void m();
  };
};
} // namespace ScopeA

namespace ScopeB {
// Non-template-id out-of-scope declarators and tags: scope error suppresses
// -Wtemplate-in-declaration-name.
template <class T>
template <class U>
void ScopeA::Outer<T>::template Inner<U>::m() {} // expected-error {{cannot define or redeclare 'm' here because namespace 'ScopeB' does not enclose namespace 'Inner'}}

template <class T>
template <class U>
struct ScopeA::Outer<T>::template Inner<U>::Sub {}; // expected-error {{cannot define or redeclare 'Sub' here because namespace 'ScopeB' does not enclose namespace 'Inner'}}

// Template-id specializations: scope check is deferred, so
// -Wtemplate-in-declaration-name still fires before the specialization error.
template <>
void ScopeA::template f<int>(int) {} // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
                                     // expected-error@-1 {{function template specialization of 'f' not in a namespace enclosing 'ScopeA'}}
                                     // expected-note@10 {{explicitly specialized declaration is here}}

template <>
struct ScopeA::template X<int> {}; // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
                                   // expected-error@-1 {{class template specialization of 'X' not in a namespace enclosing 'ScopeA'}}
                                   // expected-note@12 {{explicitly specialized declaration is here}}
} // namespace ScopeB

// Class-scope extra qualification and member qualification suppress
// -Wtemplate-in-declaration-name.
struct ClassSelf {
  template <class T>
  void f(T);
  template <class T>
  struct X;
  template <class T, class U>
  struct P;

  template <>
  void ClassSelf::template f<int>(int) {} // expected-error {{extra qualification on member 'f'}}
  template <>
  struct ClassSelf::template X<int> {}; // expected-error {{extra qualification on member 'X'}}
  template <class T>
  struct ClassSelf::template P<T, int> {}; // expected-error {{extra qualification on member 'P'}}
};

struct ClassOther {
  template <>
  void ScopeA::template f<double>(double) {} // expected-error {{non-friend class member 'f' cannot have a qualified name}}
  template <>
  struct ScopeA::template X<double> {}; // expected-error {{non-friend class member 'X' cannot have a qualified name}}
                                        // expected-error@-1 {{class template specialization of 'X' not in a namespace enclosing 'ScopeA'}}
                                        // expected-note@12 {{explicitly specialized declaration is here}}
};
