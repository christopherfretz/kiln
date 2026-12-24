// `no_builtin` belongs to the definition that has it: an instantiation of a
// template with the attribute on its definition has it, an explicit
// specialization has only its own (clang: no `InheritableAttr`; WP-4505).
// Members of a class template, function templates and member templates.
//@ expect: ir
//@ args: --target=x86_64-unknown-linux-gnu -ftrivial-auto-var-init=uninitialized
extern "C" void* memset(void*, int, unsigned long);
template <class T> struct K {
  static void instantiated(char*);
  static void specialized(char*);
  static void own(char*);
  static void declared(char*);
};
template <class T> __attribute__((no_builtin)) void K<T>::instantiated(char* p) { memset(p, 0, 8); }
template <class T> __attribute__((no_builtin)) void K<T>::specialized(char* p) { memset(p, 0, 8); }
template <class T> __attribute__((no_builtin)) void K<T>::own(char* p) { memset(p, 0, 8); }
template <class T> __attribute__((no_builtin)) void K<T>::declared(char* p) { memset(p, 0, 8); }
template <> void K<int>::specialized(char* p) { memset(p, 0, 8); }
template <> __attribute__((no_builtin("memcpy"))) void K<int>::own(char* p) { memset(p, 0, 8); }
template <> void K<int>::declared(char* p);
void members(char* p) {
  K<int>::instantiated(p);
  K<int>::specialized(p);
  K<int>::own(p);
  K<int>::declared(p);
}

template <class T> __attribute__((no_builtin)) void f(char* p) { memset(p, 0, 8); }
template <> void f<int>(char* p) { memset(p, 0, 8); }
// A use formed this one before it was written.
using Formed = decltype(f<long>(nullptr));
template <> void f<long>(char* p) { memset(p, 0, 8); }
struct S { template <class T> void m(char* p); };
template <class T> __attribute__((no_builtin)) void S::m(char* p) { memset(p, 0, 8); }
template <> void S::m<int>(char* p) { memset(p, 0, 8); }
template <class T> struct L { template <class U> void m(char* p); };
template <class T> template <class U> __attribute__((no_builtin)) void L<T>::m(char* p) { memset(p, 0, 8); }
template <> template <> void L<int>::m<int>(char* p) { memset(p, 0, 8); }
void templates(char* p) {
  f<char>(p);
  f<int>(p);
  f<long>(p);
  S().m<char>(p);
  S().m<int>(p);
  L<int>().m<int>(p);
}
