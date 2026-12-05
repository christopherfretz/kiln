// WP-4467: instantiation rechecks alloc_align with the static signature.
//@ std: c++23
//@ verify
template<class T> struct Allocation { static void *align(T, T); };
template<class T> __attribute__((alloc_align(3))) void *Allocation<T>::align(T, T) { return nullptr; } // expected-error {{'alloc_align' attribute parameter 1 is out of bounds}}
void *run() { return Allocation<int>::align(64, 1); } // expected-note {{in instantiation of template class 'Allocation<int>' requested here}}

struct Print { static void f(unsigned, const char *, ...); };
__attribute__((format(printf, 3, 4))) void Print::f(unsigned, const char *, ...) {}
void print() {
  Print::f(0, "%d", "x");
  Print::f(1, "%s", "%d", "x"); // expected-warning {{format specifies type 'int' but the argument has type 'const char *'}}
}
