// An explicit specialization that returns, of a template with GNU `noreturn`
// (either spelling) only on a later declaration: the attribute is part of the
// function type of the declaration that has it, and the specialization's type
// is the first declaration's, so its calls return (clang; WP-4505). When it is
// compiled as noreturn, the code after the call is gone and the program
// crashes or loops.
//@ expect: run
//@ args: -O2
//@ stdout: member 1 2 class 3 4 5 6 function 7 8 plain 9 10 template 11 12
extern "C" int printf(const char*, ...);
extern "C" void exit(int);
int n;

template <class T> struct Member { static void a(); static void b(); };
template <class T> [[gnu::noreturn]] void Member<T>::a() { exit(3); }
template <class T> __attribute__((noreturn)) void Member<T>::b() { exit(3); }
template <> void Member<int>::a() { printf(" %d", ++n); }
template <> void Member<int>::b() { printf(" %d", ++n); }

template <class T> struct A { A(); ~A(); };
template <class T> [[gnu::noreturn]] A<T>::A() { exit(4); }
template <class T> [[gnu::noreturn]] A<T>::~A() { exit(4); }
template <> A<int>::A() { printf(" %d", ++n); }
template <> A<int>::~A() { printf(" %d", ++n); }
template <class T> struct B { B(); ~B(); };
template <class T> __attribute__((noreturn)) B<T>::B() { exit(5); }
template <class T> __attribute__((noreturn)) B<T>::~B() { exit(5); }
template <> B<int>::B() { printf(" %d", ++n); }
template <> B<int>::~B() { printf(" %d", ++n); }

template <class T> void fa();
template <class T> [[gnu::noreturn]] void fa() { exit(6); }
template <> void fa<int>() { printf(" %d", ++n); }
template <class T> void fb();
template <class T> __attribute__((noreturn)) void fb() { exit(6); }
template <> void fb<int>() { printf(" %d", ++n); }

struct Plain { template <class U> static void a(); template <class U> static void b(); };
template <class U> [[gnu::noreturn]] void Plain::a() { exit(7); }
template <class U> __attribute__((noreturn)) void Plain::b() { exit(7); }
template <> void Plain::a<int>() { printf(" %d", ++n); }
template <> void Plain::b<int>() { printf(" %d", ++n); }

template <class T> struct Templ { template <class U> static void a(); template <class U> static void b(); };
template <class T> template <class U> [[gnu::noreturn]] void Templ<T>::a() { exit(8); }
template <class T> template <class U> __attribute__((noreturn)) void Templ<T>::b() { exit(8); }
template <> template <> void Templ<int>::a<int>() { printf(" %d", ++n); }
template <> template <> void Templ<int>::b<int>() { printf(" %d", ++n); }

int main() {
  printf("member");
  Member<int>::a();
  Member<int>::b();
  printf(" class");
  { A<int> a; }
  { B<int> b; }
  printf(" function");
  fa<int>();
  fb<int>();
  printf(" plain");
  Plain::a<int>();
  Plain::b<int>();
  printf(" template");
  Templ<int>::a<int>();
  Templ<int>::b<int>();
  printf("\n");
}
