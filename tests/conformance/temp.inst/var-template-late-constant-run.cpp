//@ expect: run
//@ std: c++20
//@ skip(clang): clang 22 and 19 leave such a constant undefined
// WP-5674: a `const` integer or a reference that is a static data member
// template, used before its out-of-class definition, is still defined at the
// end of the translation unit when that definition has an initializer
// ([temp.point]/7); without one it stays undefined
// (var-template-late-required-init.cpp).
struct M {
  template<class T> static const T constant;
  template<class T> static T &reference;
};
const int *address() { return &M::constant<int>; }
int &object() { return M::reference<int>; }
int variable = 7;
template<class T> const T M::constant = T(5);
template<class T> T &M::reference = variable;
int main() { return *address() == 5 && &object() == &variable ? 0 : 1; }
