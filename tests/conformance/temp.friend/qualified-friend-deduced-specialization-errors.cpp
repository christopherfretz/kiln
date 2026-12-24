// [temp.friend]/1.4, [temp.deduct.decl], [except.spec]/4 (WP-5992):
// qualified friend function declarations that name no specialization of a
// function template: one declared after the class, one whose deduction
// fails or leaves a parameter undeduced, one with another return type, and
// one found through a using-directive or a using-declaration only. A
// specialization that is found, but whose declaration conflicts with it:
// exception specification, `= 0`, and a friend that defines.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 42:22 error "friend declaration of 'later' does not match any declaration in namespace 'acme'"
//@ diag: 43:22 error "friend declaration of 'pointer' does not match any declaration in namespace 'acme'"
//@ diag: 31:24 note "candidate template ignored"
//@ diag: 44:22 error "friend declaration of 'undeduced' does not match any declaration in namespace 'acme'"
//@ diag: 32:33 note "candidate template ignored"
//@ diag: 45:23 error "friend declaration of 'ret' does not match any declaration in namespace 'acme'"
//@ diag: 33:24 note "candidate template ignored"
//@ diag: 46:22 error "friend declaration of 'directive' does not match any declaration in namespace 'acme'"
//@ diag: 47:22 error "exception specification in declaration does not match previous declaration"
//@ diag: 47:22 note "previous declaration is here"
//@ diag: 48:22 error "'no_throw<S>' is missing exception specification 'noexcept'"
//@ diag: 48:22 note "previous declaration is here"
//@ diag: 49:22 error "friend declaration cannot have a pure-specifier"
//@ diag: 50:22 error "friend declaration of 'used' does not match any declaration in namespace 'acme'"
//@ diag: 51:14 error "friend function definition cannot be qualified with '::acme"
namespace other {
template <class T> int directive(T &);
template <class T> int used(T &);
} // namespace other
namespace acme {
template <class T> int pointer(T *);
template <class T, class U> int undeduced(T &);
template <class T> int ret(T &);
template <class T> int throws(T &);
template <class T> int no_throw(T &) noexcept;
template <class T> int pure(T &);
template <class T> int defined(T &);
using namespace other;
using other::used;
} // namespace acme
class S {
  friend int ::acme::later(S &);
  friend int ::acme::pointer(S &);
  friend int ::acme::undeduced(S &);
  friend long ::acme::ret(S &);
  friend int ::acme::directive(S &);
  friend int ::acme::throws(S &) noexcept;
  friend int ::acme::no_throw(S &);
  friend int ::acme::pure(S &) = 0;
  friend int ::acme::used(S &);
  friend int ::acme::defined(S &) { return 0; }
};
namespace acme {
template <class T> int later(T &);
}
