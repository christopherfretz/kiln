// [dcl.attr.noreturn]/1: the first declaration of a function shall specify
// `[[noreturn]]` if any declaration does. clang checks the first written
// specialization against the match formed from the primary and notes
// the specialization itself. For a later redeclaration it notes the
// preceding written declaration.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 16:15 error "'noreturn' attribute does not appear on the first declaration"
//@ diag: 16:31 note "previous declaration is here"
//@ diag: 25:15 error "'noreturn' attribute does not appear on the first declaration"
//@ diag: 24:18 note "previous declaration is here"
//@ diag: 29:27 error "'noreturn' attribute does not appear on the first declaration"
//@ diag: 29:53 note "previous declaration is here"
template <class T> void nr2();
template <> [[noreturn]] void nr2<int>();
template <> [[noreturn]] void nr2<int>() { throw 1; }

template <class T> [[noreturn]] void marked();
template <> [[noreturn]] void marked<int>();
template <> [[noreturn]] void marked<int>() { throw 1; }

template <class T> void late();
template <> void late<int>();
template <> [[noreturn]] void late<int>();
template <> [[noreturn]] void late<int>() { throw 1; }

template <class A> struct Box { template <class T> void f(); };
template <> template <> [[noreturn]] void Box<int>::f<int>();
