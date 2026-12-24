// [class.mem.general]/10, [temp.friend]/1 (WP-5992): a noexcept-specifier
// that depends on the class template's parameter, on a qualified friend
// that names a specialization by deduction, is substituted with the class's
// argument and compared with the template's specification in each
// specialization of the class: `S<int>` is valid, `S<char>` is not. The
// friend with a template argument list behaves the same.
//@ skip(clang): clang 19/22 substitute the argument of `f`, `S<int>`, for `U` and find it incomplete
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 21:22 error "exception specification in declaration does not match previous declaration"
//@ diag: 28:9 note "in instantiation of template class 'S<char>' requested here"
//@ diag: 21:22 note "previous declaration is here"
//@ diag: 24:22 error "exception specification in declaration does not match previous declaration"
//@ diag: 29:9 note "in instantiation of template class 'E<char>' requested here"
//@ diag: 24:22 note "previous declaration is here"
namespace acme {
template <class T> int f(T &) noexcept;
}
template <class U> class S {
  friend int ::acme::f(S<U> &) noexcept(sizeof(U) == sizeof(int));
};
template <class U> class E {
  friend int ::acme::f<>(E<U> &) noexcept(sizeof(U) == sizeof(int));
};
S<int> s;
E<int> e;
S<char> sc;
E<char> ec;
