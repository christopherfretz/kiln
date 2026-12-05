// WP-4615: unqualified explicit declarations can find one template
// in the inline set, or pick a function template from an overload set.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags

namespace Sole {
inline namespace I {
template<class T> struct C {};
template<class T> T v = T{};
template<class T> T f(T t) { return t; }
}
template struct C<int>;
extern template struct C<short>;
template<> struct C<long> {};
template int v<int>;
extern template short v<short>;
template<> long v<long> = 3;
template int f<int>(int);
extern template short f(short);
template<> long f(long t) { return t; }
}

namespace NonInline {
template<class T> struct C {};
template<class T> T v = T{};
template<class T> T f(T t) { return t; }
namespace I {
template<class T> struct C {};
template<class T> T v = T{};
template<class T> T f(T t) { return t; }
}
template struct C<int>;
template<> struct C<long> {};
template int v<int>;
template<> long v<long> = 3;
template int f(int);
template<> long f<long>(long t) { return t; }
}

namespace Inside {
template<class T> struct C {};
template<class T> T v = T{};
template<class T> T f(T t) { return t; }
inline namespace I {
template<class T> struct C {};
template<class T> T v = T{};
template<class T> T f(T t) { return t; }
template struct C<int>;
template<> struct C<long> {};
template int v<int>;
template<> long v<long> = 3;
template int f(int);
template<> long f<long>(long t) { return t; }
}
}

namespace Overloads {
template<class T> T f(T t) { return t; }
inline namespace I { template<class T> T f(T *t) { return *t; } }
template int f<int>(int *);
extern template short f(short *);
template<> long f(long *t) { return *t; }
template<> char f<char>(char t) { return t; }
}
