// [dcl.array]/1: the element type of an array in a template may be an alias
// template that ignores its argument (`X<T>` is `E`). The array is checked where
// it is written: the instantiation is valid after a definition that raises the
// enumeration's alignment above its size (it was rejected, "size of array element
// ..."; WP-6345).
//@ std: c++20
//@ expect: run
//@ stdout: constant bound 3 3 6 3
//@ stdout: dependent bound 4 3
extern "C" int printf(const char *, ...);
enum E : char;
template <class T> using X = E;
template <class T> using Y = X<T>[3];
template <class T> constexpr int size() { return sizeof(X<T>[3]); }
template <class T> int local() { X<T> a[3] = {}; return sizeof(a) + a[2]; }
template <class T> int rows() { X<T> a[3][2]; return sizeof(a); }
template <class T> int alias() { Y<T> a; return sizeof(a); }
template <class T> int bound() { X<T> a[sizeof(T)]; return sizeof(a); }
template <class T, int N> int value() { return sizeof(X<T>[N]); }
enum __attribute__((aligned(8))) E : char { Z };
int main() {
  constexpr int constant = size<int>();
  printf("constant bound %d %d %d %d\n", constant, local<int>(), rows<int>(), alias<int>());
  printf("dependent bound %d %d\n", bound<int>(), value<int, 3>());
}
