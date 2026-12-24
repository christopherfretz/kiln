// [temp.dep.type]/1, /5.4: `C` in `struct L : C` is the current instantiation, not a
// dependent base, and has none itself: no instantiation can find an `A` in `L`. clang 22
// and g++ 13, 14 and 16.1 reject these lines at the definition; clang 19 accepts them, and
// so does kiln at that level (p3-member-qualifier-own-class-as-base-cxx19.cpp) (WP-5817).
//@ expect: compile-fail
//@ args: -fclang-compat=22
//@ skip(clang): the option is kiln's; clang 22 gives the same three errors
//@ diag: 14 error "use of undeclared identifier 'A'"
//@ diag: 15 error "use of undeclared identifier 'A'"
//@ diag: 19 error "use of undeclared identifier 'A'"
template <class T> struct C {
  struct H;
  int f() {
    struct L : C { int g() { return this->A::m(); } };
    struct K : C<T> { int g() { return this->A::m(); } };
    return 0;
  }
};
template <class T> struct C<T>::H : C { int g() { return this->A::m(); } };
