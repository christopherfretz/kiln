// [temp.friend]: a friend class template whose qualifier is a dependent type
// parameter (`T::X`, `T::Y::X`) cannot be matched in the template definition;
// clang ignores it with -Wunsupported-friend (clang 22 omits the trailing '::';
// the -19 twin checks the clang 19 spelling).
//@ requires: clang>=22
//@ expect: compile-ok
//@ strict-diags
//@ diag: 12:38 warning "dependent nested name specifier 'T' for friend template declaration is not supported; ignoring this friend declaration"
//@ diag: 13:41 warning "dependent nested name specifier 'T::Y' for friend template declaration is not supported; ignoring this friend declaration"
struct H { template <class U> struct X; struct Y { template <class U> struct X; }; };
template <class T> struct S {
  template <class U> friend class T::X;
  template <class U> friend class T::Y::X;
};
S<H> s;
