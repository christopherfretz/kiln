// `enable_if` on both declarations of a class template's member function: the
// instantiation has it once, in its attributes and in its mangled name (clang
// does not inherit it: declarations that differ in it are different functions;
// WP-4505).
//@ expect: ir
//@ args: --target=x86_64-unknown-linux-gnu
template <class T> struct K {
  static int one(int n) __attribute__((enable_if(n > 0, "a")));
  static int two(int n) __attribute__((enable_if(n > 0, "a"), enable_if(n < 9, "b")));
};
template <class T> int K<T>::one(int n) __attribute__((enable_if(n > 0, "a"))) { return 1; }
template <class T> int K<T>::two(int n) __attribute__((enable_if(n > 0, "a"), enable_if(n < 9, "b"))) { return 2; }
int u() { return K<int>::one(2) + K<int>::two(2); }
