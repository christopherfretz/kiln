struct Later;
template <class U> struct Q { Q() noexcept(sizeof(U) == 4) {} };
template <class T> int use(T);
// One namespace each: what is substituted or instantiated between the
// trait's computation and the error.
namespace class_template {
template <class U> struct W { static constexpr bool v = noexcept(Q<U>()); };
template <class U> struct P { P() noexcept(W<U>::v) {} };
struct Z { P<Later> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L2;
namespace variable_template {
template <class U> constexpr bool v = noexcept(Q<U>());
template <class U> struct P { int k = v<U>; };
struct Z { P<L2> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L3;
namespace concepts {
template <class U> concept C = noexcept(Q<U>());
template <class U> struct P { P() noexcept(C<U>) {} };
struct Z { P<L3> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L4;
namespace signature {
template <bool B> struct bool_ { static constexpr bool value = B; };
template <class U, class T> bool_<noexcept(Q<U>())> g(T);
template <class U> struct P { P() noexcept(decltype(g<U>(0))::value) {} };
struct Z { P<L4> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L5;
namespace lambda {
template <class U> struct P { int k = [] { return int(noexcept(Q<U>())); }(); };
struct Z { P<L5> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L6;
namespace generic_lambda {
template <class U> struct P { P() noexcept([](auto x) { return x + noexcept(Q<U>()); }(1)) {} };
struct Z { P<L6> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L7;
namespace default_argument {
template <class U> constexpr bool g(bool b = noexcept(Q<U>())) { return b; }
template <class U> struct P { P() noexcept(g<U>()) {} };
struct Z { P<L7> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L8;
namespace default_template_argument {
template <class U, bool B = noexcept(Q<U>())> constexpr bool g() { return B; }
template <class U> struct P { P() noexcept(g<U>()) {} };
struct Z { P<L8> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L9;
namespace return_type {
template <class U> constexpr auto g() { return noexcept(Q<U>()); }
template <class U> struct P { P() noexcept(g<U>()) {} };
struct Z { P<L9> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct Later { int i; };
struct L2 { int i; };
struct L3 { int i; };
struct L4 { int i; };
struct L5 { int i; };
struct L6 { int i; };
struct L7 { int i; };
struct L8 { int i; };
struct L9 { int i; };
