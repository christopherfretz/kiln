// `constructor` / `destructor` of a class template's member in the class and
// on its definition: the definition's priority is the one used, as clang
// merges the earlier declaration's attribute only when the later one has
// none of the kind, and the function runs once (WP-4505). Members of nested
// classes and partial specializations take the attribute the same way.
//@ expect: run
//@ stdout: a200 m250 c300 both nested partial main bye
extern "C" int printf(const char*, ...);
template <class T> struct K {
  __attribute__((constructor(300))) static void a();
  __attribute__((constructor)) static void both();
  __attribute__((constructor(300))) static void c();
  static void bye();
  struct N { static void n(); };
};
template <class T> struct P;
template <class T> struct P<T*> { static void p(); };
template <class T> __attribute__((constructor(200))) void K<T>::a() { printf("a200 "); }
template <class T> __attribute__((constructor)) void K<T>::both() { printf("both "); }
template <class T> void K<T>::c() { printf("c300 "); }
template <class T> __attribute__((destructor(200))) void K<T>::bye() { printf("bye\n"); }
template <class T> __attribute__((constructor)) void K<T>::N::n() { printf("nested "); }
template <class T> __attribute__((constructor)) void P<T*>::p() { printf("partial "); }
__attribute__((constructor(250))) void m() { printf("m250 "); }
template struct K<int>;
template struct P<int*>;
int main() { printf("main "); }
