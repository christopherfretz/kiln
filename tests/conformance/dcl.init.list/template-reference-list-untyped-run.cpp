// [dcl.init.list]/3.9-10, [temp.res]: a reference variable of a template, initialized
// from a list whose element does not depend on a template parameter. If the type of the
// reference does, the list has no type before the instantiation, and nothing may
// evaluate it there: kiln stopped with an internal error, for a template that is never
// instantiated as well (WP-6441). Each function stores to its element after the
// initialization, so it returns another value if the reference has a copy, except the
// ones that need a temporary (WP-6525, WP-6583).
//@ expect: run
//@ std: c++20
//@ stdout: similar 111111111111
//@ stdout: same type 11
//@ stdout: temporaries 11111
//@ stdout: discarded 1
extern "C" int printf(const char *, ...);
int k;
enum E { e0, e1 };
struct K {
  int *p;
  operator int *&() { return p; }
};

// The element's type is similar to the referee's.
template <class T> int array() { int q[2] = {0, 5}; const T (&r)[2] = {q}; q[1] = 6; return r[1] == 6; }
template <class T> int direct() { int q[2] = {0, 5}; const T (&r)[2]{q}; q[1] = 6; return r[1] == 6; }
template <int N> int bound() { int q[2] = {0, 5}; const int (&r)[N] = {q}; q[1] = 6; return r[1] == 6; }
template <class T> int no_bound() { int q[2] = {0, 5}; const T (&r)[] = {q}; q[1] = 6; return r[1] == 6; }
template <class T> int two() { int q[2][2] = {{0, 5}, {1, 2}}; const T (&r)[2][2] = {q}; q[1][1] = 9; return r[1][1] == 9; }
template <class T> int pointer() { int *q = nullptr; const T *const &r = {q}; q = &k; return r == &k; }
template <class T> int pointers() { int *q[2] = {}; const T *const (&r)[2] = {q}; q[1] = &k; return r[1] == &k; }
template <class T> int xvalue() { int q[2] = {0, 5}; const T (&&r)[2] = {static_cast<int (&&)[2]>(q)}; q[1] = 6; return r[1] == 6; }
template <class T> int static_local() { static int q[2] = {0, 5}; static const T (&r)[2]{q}; q[1] = 6; return r[1] == 6; }
template <class T> int lambda() { int q[2] = {0, 5}; return [&] { const T (&r)[2] = {q}; q[1] = 7; return r[1]; }() == 7; }
int g[2] = {1, 2};
template <class T> struct Static { static const T (&r)[2]; };
template <class T> const T (&Static<T>::r)[2] = {g};
template <class T> const T (&variable)[2] = {g};

// The same type.
template <class T> int same() { const int q[2] = {0, 5}; const T (&r)[2] = {q}; return r[1] == 5; }
template <class T> int same_enumeration() { E v = e1; const T &r{v}; v = e0; return r == e0; }

// A temporary: an enumeration for `int`, a class with a conversion function, braces.
template <class T> int enumeration() { E v = e1; const T &r{v}; v = e0; return r == 1; }
template <class T> int conversion() { K c{nullptr}; const T *const &r{c}; c.p = &k; return r == nullptr; }
template <class T> int other() { int q = 1; const long &r = {q}; q = 2; return r == 1; }
template <class T> int braces() { int *q = nullptr; const int *const &r = {{q}}; q = &k; return r == nullptr; }
template <class T> int dependent_braces() { int *q = nullptr; const T *const &r = {{q}}; q = &k; return r == nullptr; }

// Never instantiated.
template <class T> int unused_array() { int q[2] = {0, 5}; const T (&r)[2] = {q}; return r[1]; }
template <class T> int unused_pointer() { int *q = nullptr; const T *const &r = {q}; return r == nullptr; }
template <class T> int discarded() {
  if constexpr (sizeof(T) == 0) { const int q[2] = {0, 5}; const T (&r)[2] = {q}; return r[1]; }
  return 1;
}

int main() {
  g[1] = 8;
  printf("similar %d%d%d%d%d%d%d%d%d%d%d%d\n", array<int>(), direct<int>(), bound<2>(), no_bound<int>(), two<int>(),
         pointer<int>(), pointers<int>(), xvalue<int>(), static_local<int>(), lambda<int>(), Static<int>::r[1] == 8,
         variable<int>[1] == 8);
  printf("same type %d%d\n", same<int>(), same_enumeration<E>());
  printf("temporaries %d%d%d%d%d\n", enumeration<int>(), conversion<int>(), other<int>(), braces<int>(), dependent_braces<int>());
  printf("discarded %d\n", discarded<int>());
}
