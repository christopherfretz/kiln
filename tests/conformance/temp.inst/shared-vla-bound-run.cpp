//@ expect: run
//@ std: c++20
//@ args: -Wno-vla-cxx-extension
//@ skip(gcc): g++ rejects a type-id of variably modified type in these expressions
// WP-5674: a GNU extension: `sizeof` of a variably modified type evaluates its
// array bounds, and so does a cast to one. In a template, what the bounds name
// is used by the instantiation, also if the expression does not depend on the
// template's parameters: `operand` read 0 from a variable nobody instantiated.
int size(int n) { return n; }
struct Bound { int n; Bound(int x) : n(x) {} ~Bound() {} };
template<int N> int number = size(N);
template<int N> Bound object = Bound(N);
template<int N> thread_local int local = size(N);
int cells[100];
template<class T> int type() { return sizeof(int[number<1>]) / sizeof(int); }
template<class T> int member() { return sizeof(int[object<2>.n]) / sizeof(int); }
template<class T> int thread() { return sizeof(int[local<3>]) / sizeof(int); }
template<class T> int argument() { return sizeof(int[size(number<4>)]) / sizeof(int); }
template<class T> int two() { return sizeof(int[number<5>][number<6>]) / sizeof(int); }
template<class T> int nested() { return sizeof(char[sizeof(char[number<7>])]); }
template<class T> int closure() { return [] { return sizeof(char[number<8>]); }(); }
template<class T> long cast() { return reinterpret_cast<int *>(((int (*)[number<9>])cells) + 1) - cells; }
template<class T> int operand() { return sizeof(*(int (*)[number<10>])cells) / sizeof(int); }
// The size of a pointer to such an array is a constant.
template<class T> int pointer() { return sizeof(int (*)[number<11>]) == sizeof(void *); }
// The operand of `sizeof` is evaluated, with the functions it calls, in a
// template and outside one.
template<int N> int plain = N;
template<int N> int function() { return N; }
template<int N> struct Class { int n; Class() : n(N) {} ~Class() { n = 0; } operator bool() const { return n; } };
template<class T> int variable_operand() { int n = 3; int a[n][n]; return sizeof(*(plain<1> ? &a[1] : &a[0])) / sizeof(int); }
template<class T> int function_operand() { int n = 3; int a[n][n]; return sizeof(*(function<1>() ? &a[1] : &a[0])) / sizeof(int); }
template<class T> int class_operand() { int n = 3; int a[n][n]; return sizeof(*(Class<1>() ? &a[1] : &a[0])) / sizeof(int); }
// The bound of a type operand of `alignof` is used, an expression operand is
// not evaluated.
int made;
struct Counted { int n; Counted(int i) : n(i) { made += i; } };
template<int N> Counted counted = N;
template<class T> int alignment() { int n = 3; int a[n][n]; return (alignof(int[counted<1>.n]) != 0) + (alignof(a[counted<2>.n]) != 0); }
int no_template() {
  int n = 3;
  int a[n][n];
  return (sizeof(*(plain<2> ? &a[1] : &a[0])) + sizeof(*(function<2>() ? &a[1] : &a[0])) + sizeof(*(Class<2>() ? &a[1] : &a[0]))) / sizeof(int);
}
int main() {
  if (variable_operand<int>() != 3 || function_operand<int>() != 3 || class_operand<int>() != 3 || no_template() != 9) return 4;
  if (alignment<int>() != 2 || made != 1) return 5;
  if (type<int>() != 1 || member<int>() != 2 || thread<int>() != 3 || argument<int>() != 4) return 1;
  if (two<int>() != 30 || nested<int>() != 7 || closure<int>() != 8) return 2;
  return cast<int>() == 9 && operand<int>() == 10 && pointer<int>() ? 0 : 3;
}
