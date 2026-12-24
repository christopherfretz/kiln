// [expr.typeid]/3, [expr.const]/21, [temp.inst]/8: the operand of a `typeid`
// that is a glvalue of polymorphic class type is evaluated, so in a
// constant-expression, also one inside an unevaluated operand, and in a
// constraint whose satisfaction is decided, the variable it names is needed for
// constant evaluation and is instantiated (WP-5599).
//@ expect: compile-ok
//@ std: c++20
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { constexpr virtual ~P() {} };
struct D : P {};
inline constexpr D d;
template<class T, int N> constexpr const P &v = d;
template<class T, int N> const P &c = d;
template<class T, int N> struct A {
    static constexpr const P &i = d;
    static const P &o;
};
template<class T, int N> const P &A<T, N>::o = d;
template<bool> struct B;
template<> struct B<true> { static constexpr int n = 1; };

// A constant-expression.
static_assert(&typeid(v<int, 1>) == &typeid(D));
static_assert(&typeid(c<int, 1>) == &typeid(D));
static_assert(&typeid(A<int, 1>::i) == &typeid(D));
static_assert(&typeid((A<int, 1>::o)) == &typeid(D));
static_assert(&typeid((&typeid(v<int, 2>) == &typeid(D), d)) == &typeid(D));
extern int bound[&typeid(v<int, 3>) == &typeid(D) ? 1 : -1];
enum { en = 1 / int(&typeid(v<int, 4>) == &typeid(D)) };
static_assert(B<&typeid(v<int, 5>) == &typeid(D)>::n);
void ns() noexcept(&typeid(v<int, 6>) == &typeid(D));
static_assert(noexcept(ns()));
constexpr bool cv = &typeid(v<int, 7>) == &typeid(D);
static_assert(cv);

// In an unevaluated operand.
constexpr auto n1 = sizeof(int[&typeid(v<int, 11>) == &typeid(D) ? 1 : -1]);
constexpr auto n2 = sizeof(int[&typeid(A<int, 11>::i) == &typeid(D) ? 1 : -1]);
constexpr auto n3 = sizeof(int[&typeid(A<int, 11>::o) == &typeid(D) ? 1 : -1]);
using n4 = decltype(static_cast<int (*)[&typeid(v<int, 12>) == &typeid(D) ? 1 : -1]>(nullptr));
static_assert(noexcept(B<&typeid(v<int, 13>) == &typeid(D)>::n));
static_assert(alignof(int[&typeid(v<int, 14>) == &typeid(D) ? 1 : -1]) == alignof(int));

// In a nested requirement.
static_assert(requires { requires &typeid(v<int, 21>) == &typeid(D); });
static_assert(requires { requires &typeid(A<int, 21>::i) == &typeid(D); });
static_assert(requires { requires &typeid(A<int, 21>::o) == &typeid(D); });
static_assert(requires { requires requires { requires &typeid(v<int, 22>) == &typeid(D); }; });

// In a concept and a requires-clause.
template<class T> concept C1 = &typeid(v<int, 31>) == &typeid(D) && sizeof(T) > 0;
static_assert(C1<int>);
template<class T> concept C2 = &typeid(A<int, 31>::i) == &typeid(D) && sizeof(T) > 0;
constexpr auto n5 = sizeof(int[C2<int> ? 1 : -1]);
template<class T> concept C3 = &typeid(v<T, 32>) == &typeid(D);
static_assert(C3<int>);
template<class T> requires (&typeid(A<int, 33>::o) == &typeid(D)) constexpr int h(T) { return 1; }
static_assert(h(0) == 1);

// In a template: not dependent, and dependent.
template<class T> int f() {
    static_assert(&typeid(v<int, 41>) == &typeid(D));
    static_assert(&typeid(v<T, 42>) == &typeid(D));
    static_assert(requires { requires &typeid(v<int, 43>) == &typeid(D); });
    static_assert(requires { requires &typeid(v<T, 44>) == &typeid(D); });
    int a[sizeof(int[&typeid(v<int, 45>) == &typeid(D) ? 1 : -1])];
    int b[sizeof(int[&typeid(v<T, 46>) == &typeid(D) ? 1 : -1])];
    if constexpr (&typeid(v<int, 47>) == &typeid(D)) return sizeof(a) + sizeof(b);
    else return 0;
}
int r = f<int>();
