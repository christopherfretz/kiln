// [expr.typeid]/4, [expr.const]/21: a `typeid` in a braced-init-list of an
// unevaluated operand, whose narrowing check may need the values the list
// names. An operand substituted there names its variables again and
// instantiates no function, as clang (WP-5599).
//@ expect: compile-ok
//@ std: c++20
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); };
const P &g(int);
struct W { bool b; };
struct C { constexpr C(bool) {} };
template<class T> constexpr int bad() { return T::none; }

template<class T> int aggregate() {
    constexpr auto n = sizeof(W{true || &typeid(g(bad<T>())) != nullptr});
    return n;
}
int r = aggregate<int>();

template<class T> void calls() {
    int a1 = sizeof(W{&typeid(g(bad<T>())) != nullptr});
    int a2 = sizeof(C{&typeid(g(bad<T>())) != nullptr});
    (void)a1, (void)a2;
}
template void calls<int>();
