// [temp.inst]/3: the attributes of a member function's definition start no
// instantiation. A `constructor` member never odr-used does not run: its
// class only named, only complete, or the member used unevaluated. A
// virtual one runs, as the vtable of the object uses it. A class
// instantiated before the definition with the attribute takes nothing from
// it, even when the member is used later (WP-4505).
//@ expect: run
//@ stdout: v8 main late
extern "C" int printf(const char*, ...);
template <class T> struct K { static void f(); static int g(); virtual void v(); int x; };
template <class T> __attribute__((constructor)) void K<T>::f() { printf("f%d ", (int)sizeof(T)); }
template <class T> __attribute__((constructor)) int K<T>::g() { printf("g%d ", (int)sizeof(T)); return 0; }
template <class T> __attribute__((constructor)) void K<T>::v() { printf("v%d ", (int)sizeof(T)); }
typedef K<char> onlynamed;
K<short>* ptr;
int complete = sizeof(K<int>);
int unevaluated = sizeof(K<long>::g());
K<double> obj;
template <class T> struct L { static void f(); };
L<int> before;
template <class T> __attribute__((constructor)) void L<T>::f() { printf("late\n"); }
int main() {
  printf("main ");
  L<int>::f();
}
