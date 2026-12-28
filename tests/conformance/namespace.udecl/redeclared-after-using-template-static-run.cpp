// [temp.res.general]/1: a static member, found in a template through a
// using-declaration, is the declaration that one named, also when it is a
// variable whose bound, or a function whose default argument, a redeclaration
// adds before the template. So the overload for an array of unknown bound and
// s(long) are chosen, as by clang 22 and 19; GCC 13 and 14 see what is added:
// open, WP-6484 and WP-6341 (WP-5941 pins it).
//@ expect: run
//@ stdout: dependent class: 0 2
//@ stdout: named class: 0 2
extern "C" int printf(const char *, ...);
template <class T> int bound(T (&)[]) { return 0; }
template <class T, int N> int bound(T (&)[N]) { return N; }
struct B {
  static const int a[];
  static int s(int, int);
  static int s(long);
};
struct D : B {
  using B::a;
  using B::s;
};
const int B::a[3] = {};
int B::s(int, int b = 5) { return b; }
int B::s(long) { return 2; }
template <class T> int dependent_variable() { return bound(T::a); }
template <class T> int dependent_function() { return T::s(0); }
template <class T> int named_variable(T) { return bound(D::a); }
template <class T> int named_function(T) { return D::s(0); }
int main() {
  printf("dependent class: %d %d\n", dependent_variable<D>(), dependent_function<D>());
  printf("named class: %d %d\n", named_variable(0), named_function(0));
}
