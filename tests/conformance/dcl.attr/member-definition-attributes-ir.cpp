// Attributes written only on the definition of a class template's member
// function, or there and in the class, on the instantiation (clang
// `mergeDeclAttributes`, `InstantiateAttrs`; WP-4505): the definition's
// wins over one of its kind in the class, the strictest `aligned` counts.
//@ expect: ir
//@ args: --target=x86_64-unknown-linux-gnu
template <class T> struct K {
  int noinl();
  int always();
  static int cold();
  int aligned64();
  __attribute__((aligned(64))) static int aligned_class();
  __attribute__((aligned(16))) static int aligned_def();
  __attribute__((aligned(sizeof(T) * 32))) static int aligned_dependent();
  static int minsize();
  static T* returns_nonnull(T*);
  void* alloc(unsigned long, unsigned long);
  static int opt();
  static int pure(int);
  K();
  operator int();
};
template <class T> __attribute__((noinline)) int K<T>::noinl() { return 1; }
template <class T> __attribute__((always_inline)) int K<T>::always() { return 2; }
template <class T> __attribute__((cold)) int K<T>::cold() { return 3; }
template <class T> __attribute__((aligned(64))) int K<T>::aligned64() { return 4; }
template <class T> __attribute__((aligned(16))) int K<T>::aligned_class() { return 5; }
template <class T> __attribute__((aligned(64))) int K<T>::aligned_def() { return 6; }
template <class T> int K<T>::aligned_dependent() { return 7; }
template <class T> __attribute__((minsize)) int K<T>::minsize() { return 9; }
template <class T> __attribute__((returns_nonnull)) T* K<T>::returns_nonnull(T* p) { return p; }
template <class T> __attribute__((alloc_size(2), malloc)) void* K<T>::alloc(unsigned long, unsigned long) { return 0; }
template <class T> __attribute__((noinline, optnone)) int K<T>::opt() { return 10; }
template <class T> __attribute__((pure)) int K<T>::pure(int i) { return i; }
template <class T> __attribute__((cold)) K<T>::K() {}
template <class T> __attribute__((cold)) K<T>::operator int() { return 11; }
template struct K<int>;
int use(K<long>& k) {
  return k.noinl() + k.always() + K<long>::cold() + K<long>::pure(1) + (k.alloc(1, 2) != nullptr) + k;
}
