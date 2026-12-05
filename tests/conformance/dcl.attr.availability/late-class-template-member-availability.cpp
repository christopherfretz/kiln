// A specialization whose class was already instantiated keeps the member
// attributes it had then. Out-of-line definitions can add availability
// before a later specialization is formed. WP-4468.
//@ expect: compile-ok
//@ args: --target=aarch64-linux-android30
//@ strict-diags

template<class T> struct Early { static int s(); int a(); template<class U> int b(); };
Early<int> early;
template<class T> [[clang::availability(android, unavailable)]]
int Early<T>::s() { return 1; }
template<class T> [[clang::availability(android, unavailable)]]
int Early<T>::a() { return 1; }
template<class T> template<class U> [[clang::availability(android, unavailable)]]
int Early<T>::b() { return 1; }
int use_early() { return Early<int>::s() + early.a() + early.b<int>(); }

template<class T> struct OtherPlatform { int a(); };
template<class T> [[clang::availability(ios, unavailable)]]
int OtherPlatform<T>::a() { return 1; }
int use_other_platform() { return OtherPlatform<int>{}.a(); }

template<class T> using A [[clang::availability(android, unavailable)]] = T;
template<class T> using Unused = A<T>;
template<class T> using Fixed = A<int>;
Fixed<int> fixed;
