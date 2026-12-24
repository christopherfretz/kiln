// [expr.typeid]/4: operand-in-unevaluated-list.cpp in the initializer of a
// constexpr variable and with a constructor, or with a constexpr function that
// is the operand. GCC 13, 14 and 16.1 instantiate the function there; clang 19
// and 22 and kiln do not (WP-5599).
//@ expect: compile-ok
//@ std: c++20
//@ skip(gcc): instantiates bad<int> and bad_reference<int>
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); };
const P &g(int);
struct C { constexpr C(bool) {} };
template<class T> constexpr int bad() { return T::none; }
template<class T> constexpr const P &bad_reference() { return T::none; }
template<class T> concept yes = sizeof(T) == sizeof(int);

template<class T> void f() {
    constexpr auto n1 = sizeof(C{true || &typeid(g(bad<T>())) != nullptr});
    constexpr auto n2 = sizeof(C{true ? true : &typeid(g(bad<T>())) != nullptr});
    constexpr auto n3 = sizeof(C{sizeof(T) == sizeof(int) || &typeid(g(bad<T>())) != nullptr});
    constexpr auto n4 = sizeof(C{yes<T> || &typeid(g(bad<T>())) != nullptr});
    constexpr auto n5 = sizeof(C{false || &typeid(g(bad<T>())) != nullptr});
    int n6 = sizeof(C{true || &typeid(bad_reference<T>()) != nullptr});
    static_assert(n1 + n2 + n3 + n4 + n5 == 5);
    (void)n6;
}
template void f<int>();
