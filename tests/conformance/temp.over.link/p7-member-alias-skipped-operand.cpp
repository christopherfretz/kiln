// [temp.over.link]/7: the requirements of `A` and `C` differ in the operand
// alone that `M<X>` skips, so the two `g` of `M<X>` are functionally equivalent
// and not equivalent (ill-formed, no diagnostic required). The skipped operand
// is left out, both have one signature, as in clang 19 and 22 (WP-6495).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 16:33 error "class member cannot be redeclared"
//@ diag: 15:33 note "previous declaration is here"
//@ skip(clang): clang 22 words the error differently, clang 19 the note
struct X {};
template <bool V> struct B {};
template <class T> struct M {
  template <class U> using A = B<requires { requires sizeof(T) == 4 && sizeof(U) == 4; }>;
  template <class U> using C = B<requires { requires sizeof(T) == 4 && sizeof(U) == 8; }>;
  template <class U> static int g(U, A<U> *) { return 1; }
  template <class U> static int g(U, C<U> *) { return 2; }
};
M<X> m;
