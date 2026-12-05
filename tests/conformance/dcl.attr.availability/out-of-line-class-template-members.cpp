// Availability added on an out-of-line definition is present when a later
// class specialization instantiates its member declaration. WP-4468, WP-4487.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 30:41 error "'a' is unavailable: not available on Android"
//@ diag: 26:41 note "'a' has been explicitly marked unavailable here"
//@ diag: 44:58 error "'a' is unavailable: not available on Android"
//@ diag: 33:47 note "'a' has been explicitly marked unavailable here"
//@ diag: 45:52 error "'b' is unavailable: not available on Android"
//@ diag: 33:56 note "'b' has been explicitly marked unavailable here"
//@ diag: 46:52 error "'c' is unavailable: introduced in Android 31 android"
//@ diag: 33:65 note "'c' has been explicitly marked unavailable here"
//@ diag: 47:55 error "'d' is unavailable: obsoleted in Android 29"
//@ diag: 33:74 note "'d' has been explicitly marked unavailable here"
//@ diag: 53:44 error "'a' is unavailable: not available on Android"
//@ diag: 50:44 note "'a' has been explicitly marked unavailable here"
//@ diag: 58:58 error "'a' is unavailable: not available on Android"
//@ diag: 55:65 note "'a' has been explicitly marked unavailable here"
//@ diag: 58:58 error "'a<int>' is unavailable: not available on Android"
//@ diag: 55:65 note "'a<int>' has been explicitly marked unavailable here"
//@ diag: 65:52 error "'a' is unavailable: not available on Android"
//@ diag: 61:49 note "'a' has been explicitly marked unavailable here"

namespace acme {
template<class T> struct X { static int a(); };
template<class T> __attribute__((availability(android, unavailable)))
int X<T>::a() { return 1; }
}
int use_static() { return acme::X<int>::a(); }

template<class T> struct Outer {
  template<class U> struct Inner { static int a(); int b(); int c(); int d(); };
};
template<class T> template<class U> __attribute__((availability(android, unavailable)))
int Outer<T>::Inner<U>::a() { return 1; }
template<class T> template<class U> [[clang::availability(android, unavailable)]]
int Outer<T>::Inner<U>::b() { return 1; }
template<class T> template<class U> [[clang::availability(android, strict, introduced=31)]]
int Outer<T>::Inner<U>::c() { return 1; }
template<class T> template<class U> [[clang::availability(android, obsoleted=29)]]
int Outer<T>::Inner<U>::d() { return 1; }

int use_nested_static() { return Outer<int>::Inner<int>::a(); }
int use_nested() { return Outer<int>::Inner<int>{}.b(); }
int use_strict() { return Outer<int>::Inner<int>{}.c(); }
int use_obsoleted() { return Outer<int>::Inner<int>{}.d(); }

template<class T> struct Partial;
template<class T> struct Partial<T*> { int a(); };
template<class T> __attribute__((availability(android, unavailable)))
int Partial<T*>::a() { return 1; }
int use_partial() { return Partial<int*>{}.a(); }

template<class T> struct MemberTemplate { template<class U> int a(); };
template<class T> template<class U> __attribute__((availability(android, unavailable)))
int MemberTemplate<T>::a() { return 1; }
int use_member_template() { return MemberTemplate<int>{}.a<int>(); }

template<class T> struct Multi {
  [[clang::availability(ios, unavailable)]] int a();
};
template<class T> [[clang::availability(android, unavailable)]]
int Multi<T>::a() { return 1; }
int use_multiple_platforms() { return Multi<int>{}.a(); }
