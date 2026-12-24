// GNU `noreturn` on one declaration of a template, and a specialization of it
// (clang; WP-4505). It is part of the function type: an explicit
// specialization or a friend declaration has it only from the template's first
// declaration, an instantiation of a function template from any seen by then,
// and a member of a class template only from the declaration in the class.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 31:25 warning "non-void function does not return a value"
//@ diag: 32:25 warning "non-void function does not return a value"
//@ diag: 34:26 warning "non-void function does not return a value"
//@ diag: 35:26 warning "non-void function does not return a value"
//@ diag: 42:23 warning "non-void function does not return a value"
//@ diag: 47:23 warning "non-void function does not return a value"
//@ diag: 51:29 warning "function declared 'noreturn' should not return"
//@ diag: 59:23 warning "non-void function does not return a value"
//@ diag: 66:29 warning "function declared 'noreturn' should not return"
//@ diag: 79:23 warning "non-void function does not return a value"
//@ diag: 88:25 warning "non-void function does not return a value"
//@ diag: 89:25 warning "non-void function does not return a value"
//@ diag: 96:30 warning "non-void function does not return a value"
//@ diag: 97:30 warning "non-void function does not return a value"
//@ diag: 98:31 warning "non-void function does not return a value"
//@ diag: 99:32 warning "non-void function does not return a value"
// Members of a class template: from the declaration in the class only.
template <class T> struct M { static void a(); static void b(); __attribute__((noreturn)) static void c(); };
template <class T> [[gnu::noreturn]] void M<T>::a() { for (;;) {} }
template <class T> __attribute__((noreturn)) void M<T>::b() { for (;;) {} }
template <class T> void M<T>::c() { for (;;) {} }
template <> void M<int>::a() {}
template <> void M<int>::b() {}
int m1() { M<int>::a(); }
int m2() { M<int>::b(); }
int m3() { M<int>::c(); }
int m4() { M<char>::a(); }
int m5() { M<char>::b(); }
int m6() { M<char>::c(); }

// Function templates: an explicit specialization, then an instantiation.
template <class T> void fa();
template <class T> [[gnu::noreturn]] void fa() { for (;;) {} }
template <> void fa<int>() {}
int f1() { fa<int>(); }
int f2() { fa<char>(); }
template <class T> void fb();
template <class T> __attribute__((noreturn)) void fb() { for (;;) {} }
template <> void fb<int>() {}
int f3() { fb<int>(); }
int f4() { fb<char>(); }
template <class T> __attribute__((noreturn)) void fc();
template <class T> void fc() { for (;;) {} }
template <> void fc<int>() {}
int f5() { fc<int>(); }

// On a declaration between the first and the definition.
template <class T> void fd();
template <class T> [[gnu::noreturn]] void fd();
template <class T> void fd() { for (;;) {} }
template <> void fd<int>() {}
int f6() { fd<int>(); }
int f7() { fd<char>(); }

// A use formed the specialization before it was written: it keeps its type.
template <class T> void fe();
template <class T> [[gnu::noreturn]] void fe() { for (;;) {} }
using Formed = decltype(fe<int>());
template <> void fe<int>() {}
int f8() { fe<int>(); }

// The specialization's own attribute.
template <class T> void ff();
template <class T> void ff() {}
template <> [[gnu::noreturn]] void ff<int>() { for (;;) {} }
int f9() { ff<int>(); }

// A friend declaration forms the specialization as an explicit one does.
template <class T> void fg();
template <class T> [[gnu::noreturn]] void fg() { for (;;) {} }
struct Friend { friend void fg<int>(); };
int g1() { fg<int>(); }
int g2() { fg<char>(); }

// Member templates, of a class and of a class template.
struct P { template <class U> static void a(); template <class U> static void b(); };
template <class U> [[gnu::noreturn]] void P::a() { for (;;) {} }
template <class U> __attribute__((noreturn)) void P::b() { for (;;) {} }
template <> void P::a<int>() {}
template <> void P::b<int>() {}
int p1() { P::a<int>(); }
int p2() { P::b<int>(); }
int p3() { P::a<char>(); }
template <class T> struct Q { template <class U> static void a(); template <class U> static void b(); };
template <class T> template <class U> [[gnu::noreturn]] void Q<T>::a() { for (;;) {} }
template <class T> template <class U> __attribute__((noreturn)) void Q<T>::b() { for (;;) {} }
template <> template <> void Q<int>::a<int>() {}
template <> template <> void Q<int>::b<int>() {}
int q1() { Q<int>::a<int>(); }
int q2() { Q<int>::b<int>(); }
int q3() { Q<int>::a<char>(); }
int q4() { Q<char>::b<char>(); }
