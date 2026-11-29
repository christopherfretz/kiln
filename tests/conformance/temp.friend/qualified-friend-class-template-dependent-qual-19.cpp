// [temp.friend]: clang 19 twin of qualified-friend-class-template-dependent-qual.cpp
// (trailing '::' on the nested-name-specifier).
//@ requires: clang<22
//@ expect: compile-ok
//@ strict-diags
//@ diag: 10:38 warning "dependent nested name specifier 'T::' for friend template declaration is not supported; ignoring this friend declaration"
//@ diag: 11:41 warning "dependent nested name specifier 'T::Y::' for friend template declaration is not supported; ignoring this friend declaration"
struct H { template <class U> struct X; struct Y { template <class U> struct X; }; };
template <class T> struct S {
  template <class U> friend class T::X;
  template <class U> friend class T::Y::X;
};
S<H> s;
