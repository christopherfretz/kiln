module;
extern "C" int printf(const char*, ...);
export module m;
export template <class T> struct K {
  static void f();
  __attribute__((constructor(300))) static void b();
};
template <class T> __attribute__((constructor)) void K<T>::f() { printf("f%d ", (int)sizeof(T)); }
template <class T> __attribute__((constructor(200))) void K<T>::b() { printf("b%d ", (int)sizeof(T)); }
