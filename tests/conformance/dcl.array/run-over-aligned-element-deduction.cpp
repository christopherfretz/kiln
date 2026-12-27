// [temp.deduct.general]/8, [dcl.array]/1: an array whose element size is not a
// multiple of the element's alignment is a deduction failure and makes a
// requirement false. The element is an `aligned` typedef of a class that is
// incomplete where the template is written, or a template parameter for which
// an over-aligned enumeration is given (WP-6345).
//@ std: c++20
//@ skip(gcc): rejects the templates themselves
//@ expect: run
//@ stdout: overload 2
extern "C" int printf(const char *, ...);
struct S;
typedef S AS __attribute__((aligned(16)));
template <int N> int f(AS (*)[N]) { return 1; }
template <int N> int f(...) { return 2; }
template <int N> concept Sized = requires { sizeof(AS[N]); };
struct S { int x; };
static_assert(!Sized<3>);

enum E : char;
enum __attribute__((aligned(8))) E : char { X };
template <class T, int N> concept SizedOf = requires { sizeof(T[N]); };
template <class T> concept NewOf = requires(int n) { new T[n]; };
template <class T, int N> concept NewValueOf = requires { new T[N]; };
static_assert(!SizedOf<E, 3> && SizedOf<char, 3>);
static_assert(!NewOf<E> && NewOf<char>);
static_assert(!NewValueOf<E, 3> && NewValueOf<char, 3>);
int main() {
  printf("overload %d\n", f<3>(nullptr));
}
