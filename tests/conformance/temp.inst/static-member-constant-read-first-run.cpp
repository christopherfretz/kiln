//@ expect: run
//@ std: c++20
//@ stdout: s1 s2 main
// WP-6004: a constant static data member whose type comes from its initializer
// waits for the end of the unit because a function uses it, and a member that is
// started there first reads it: it starts before that one, as with clang 19/22
// and g++ 14/16.1.
extern "C" int printf(const char *, ...);
inline int e(int i) {
  printf("s%d ", i);
  return i;
}
inline int reg(const volatile void *) { return 1; }
template <class T> struct A { static inline const auto a = T(e(1)); };
template <class T> struct B { static inline int b = reg(&A<T>::a) + e(2); };
int reader() { return B<int>::b; }
const int *constant() { return &A<int>::a; }

int main() { printf("main\n"); }
