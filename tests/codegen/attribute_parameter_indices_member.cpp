// WP-4467: allocation indices keep their source numbers, and nonnull
// uses the corresponding Clang release's explicit-object convention.
struct S {
  static void *align(unsigned, unsigned);
  static void *size(unsigned, unsigned, unsigned);
};
__attribute__((alloc_align(2))) void *S::align(unsigned, unsigned) { return nullptr; }
__attribute__((alloc_size(2, 3))) void *S::size(unsigned, unsigned, unsigned) { return nullptr; }
void *call_align(unsigned n) { return S::align(64, n); }
void *call_size(unsigned n, unsigned k) { return S::size(64, n, k); }

struct E {
  __attribute__((nonnull(3))) void nn(this E &e, int *q, int *p) {}
  __attribute__((alloc_size(3))) void *size(this E &e, unsigned n, unsigned k) { return nullptr; }
  __attribute__((alloc_align(3))) void *align(this E &e, unsigned n, unsigned k) { return nullptr; }
};
void *call_explicit(E &e, int *q, int *p, unsigned n) {
  e.nn(q, p);
  e.size(64, 1);
  return e.align(64, n);
}

template<class T> struct ST {
  static void *align(T, T);
  static void *size(unsigned, unsigned);
  static void nn(T, int *);
};
template<class T> __attribute__((alloc_align(2))) void *ST<T>::align(T, T) { return nullptr; }
template<class T> __attribute__((alloc_size(2))) void *ST<T>::size(unsigned, unsigned) { return nullptr; }
template<class T> __attribute__((nonnull(3))) void ST<T>::nn(T, int *) {}
void *call_template(unsigned n, int *p) {
  ST<unsigned>::size(64, 1);
  ST<unsigned>::nn(0, p);
  return ST<unsigned>::align(64, n);
}
