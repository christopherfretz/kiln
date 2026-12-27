// [expr.typeid]/4, [expr.const]/21: the value of a constexpr variable template
// specialization in the operand of a `typeid` in a braced-init-list of an
// unevaluated operand is a constant, so nothing narrows (WP-5599).
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): reports a narrowing non-constant-expression
namespace std {
class type_info {
public:
    virtual ~type_info();
    bool operator==(const type_info &) const;
};
}
struct P { constexpr virtual ~P() {} };
struct D : P {};
constexpr D object{};
template<class T> constexpr const P &reference = object;

template<class T> void f() {
    constexpr auto n = sizeof(char{&typeid(reference<T>) == &typeid(D) ? 5 : 1000});
    static_assert(n == 1);
}
template void f<int>();
