// A class template specialization first instantiated in the body of the
// member's own definition, or in another member's: the definition being
// parsed gives the member its `constructor` (clang's `willHaveBody`;
// WP-4505).
//@ expect: run
//@ args: -Wno-unused-value
//@ stdout: f4 g4 main
extern "C" int printf(const char*, ...);
template <class T> struct K { static void f(); static int g(); };
template <class T> __attribute__((constructor)) void K<T>::f() {
  printf("f%d ", (int)sizeof(T));
  sizeof(K<int>);
}
template <class T> struct L { static int g(); };
template <class T> __attribute__((constructor)) int L<T>::g() { return printf("g%d ", (int)sizeof(L<int>*) / 2 + 0 * (int)sizeof(L<int>)); }
int main() {
  &K<int>::f;
  &L<int>::g;
  printf("main\n");
}
