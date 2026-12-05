// Availability added on an out-of-line definition is present when a later
// class specialization instantiates its member declaration. WP-4468, WP-4487.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags

namespace acme {
template<class T> struct X { static int a(); };
template<class T> __attribute__((availability(android, unavailable)))
int X<T>::a() { return 1; }
}
int use_static() { return acme::X<int>::a(); }

template<class T> struct Outer {
  template<class U> struct Inner { static int a(); int b(); int c(); int d(); int e(); };
};
template<class T> template<class U> __attribute__((availability(android, unavailable)))
int Outer<T>::Inner<U>::a() { return 1; }
template<class T> template<class U> [[clang::availability(android, unavailable)]]
int Outer<T>::Inner<U>::b() { return 1; }
template<class T> template<class U> [[clang::availability(android, strict, introduced=31)]]
int Outer<T>::Inner<U>::c() { return 1; }
template<class T> template<class U> [[clang::availability(android, obsoleted=29)]]
int Outer<T>::Inner<U>::d() { return 1; }
template<class T> template<class U> __attribute__((availability(android, unavailable)))
int Outer<T>::Inner<U>::e() { return 1; }

int use_nested_static() { return Outer<int>::Inner<int>::a(); }
int use_nested() { return Outer<int>::Inner<int>{}.b(); }
int use_strict() { return Outer<int>::Inner<int>{}.c(); }
int use_obsoleted() { return Outer<int>::Inner<int>{}.d(); }
int use_nested_gnu() { return Outer<int>::Inner<int>{}.e(); }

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
