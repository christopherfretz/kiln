// [temp.alias], [dcl.array]/1: an array in a template whose element is an opaque
// enumeration named through an alias template is accepted after an `aligned`
// redeclaration, with a constant and an unknown bound, and overload resolution
// takes the function with the array (WP-6345).
//@ std: c++20
//@ expect: run
//@ stdout: size 2, overload 1, member 2, new 4
extern "C" int printf(const char *, ...);
template <class T, class...> using First = T;
enum E : char;
template <class T> int size() { return sizeof(First<E, T>[2]); }
template <class T> int f(T, First<E, T> (*)[2]) { return 1; }
template <class T> int f(T, ...) { return 2; }
template <class T> struct Member { static First<E, T> known[2]; static First<E, T> unknown[]; };
template <class T> int step(int n) {
  auto *p = new First<E, T>[n][2];
  int bytes = (char *)&p[2] - (char *)&p[0];
  delete[] p;
  return bytes;
}
enum __attribute__((aligned(8))) E : char;
enum E : char { X };
int main() {
  printf("size %d, overload %d, member %d, new %d\n", size<int>(), f(0, nullptr),
         (int)sizeof(Member<int>::known), step<int>(3));
}
