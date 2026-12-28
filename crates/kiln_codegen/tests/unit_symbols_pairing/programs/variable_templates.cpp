// What makes a specialization of a variable template internal, or leaves it undefined.
int sink(int);
struct D { int x; D(int); D(const D&); ~D(); };
struct K { int v; constexpr K(int x) : v(x) {} constexpr ~K() {} };
const D made();
template <class T> struct Const { using type = const T; };
template <class T> using Alias = const T;
// First declared `extern`.
template <class T> extern T e1;
template <class T> T e1 = sink(1);
template <class T> extern thread_local T e2;
template <class T> thread_local T e2 = sink(1);
template <class T> extern const T e3;
template <class T> inline const T e3 = sink(1);
template <class T> extern const K e4;
template <class T> constexpr K e4{1};
template <class T> extern int e5;
template <class T> int e5<T*> = sink(1);
template <> inline int e5<char> = sink(2);
template <class T> extern const T e6;
// Not first, or with an initializer.
template <class T> T f1 = sink(1);
template <class T> extern T f1;
template <class T> extern T f2 = sink(1);
extern "C++" template <class T> T f3 = sink(1);
// `const` by the template.
template <class T> const T c1 = sink(1);
template <class T> Alias<T> c2 = sink(1);
template <class T> const auto c3 = sink(1);
template <class T> T* const c4 = new T;
template <class T> const D c5[2] = {D(1), D(2)};
template <class T> const K c6{1};
template <class T, class U> const int c7 = sink(1);
template <class U> const int c7<int, U> = sink(1);
template <class T> thread_local const D c8(1);
template <class T> int c9 = 1;
template <class T> const int c9<T*> = sink(1);
template <> inline const int c1<char> = sink(1);
template <class T> [[gnu::visibility("default")]] const T c10 = sink(1);
struct Z { template <class T> static const T s; template <class T> static inline const T t = sink(1); };
template <class T> const T Z::s = sink(1);
// `const` by the arguments, or not at all.
template <class T> T v1 = sink(1);
template <class T> thread_local T v2 = sink(1);
template <class T> typename Const<T>::type v3 = sink(1);
template <class T> decltype(auto) v4 = made();
template <class T> const D& v5 = *new D(1);
template <class T> const int v6 = sink(1);
template <class T> int v6<T*> = sink(1);
template <class T> int v7 = sink(1);
template <> inline const int v7<int> = sink(1);
template <class T> struct Y { static const T m; };
template <class T> const T Y<T>::m = sink(1);
const void* use(int i) {
    const volatile void* r[] = {&e1<int>, &e1<const int>, &e2<int>, &e2<const int>, &e3<int>,
        &e4<int>, &e5<int*>, &e5<char>, &e6<int>, &f1<int>, &f2<int>, &f3<int>, &c1<int>, &c1<char>,
        &c2<int>, &c3<int>, &c4<int>, &c5<int>, &c6<int>, &c7<int, int>, &c8<int>, &c9<int*>,
        &c10<int>, &Z::s<int>, &Z::t<int>, &v1<int>, &v1<const int>, &v2<int>, &v2<const int>,
        &v3<int>, &v4<int>, &v5<int>, &v6<int*>, &v7<int>, &Y<int>::m};
    return (void*)r[i];
}
template <class T> const T e6 = sink(1);
