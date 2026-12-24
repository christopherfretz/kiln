//@ expect: compile-ok
//@ std: c++20
//@ args: -Wno-potentially-evaluated-expression -Wno-unused-value
//@ strict-diags
// A constraint and a constant-expression inside an unevaluated operand need
// what their evaluated `typeid` names ([temp.constr.atomic]/3, [expr.const]/21,
// [expr.typeid]/4) (WP-5599).
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { constexpr virtual ~P() {} };
struct D : P {};
inline constexpr D d;
template<class T, int N> constexpr const P &vr = d;
template<class T, int N> constexpr const P &outer = vr<T, N>;
template<class T, int N> constexpr const P &fn() { return d; }
template<class T, int N> struct S { static constexpr const P &r = d; };
#define IS_D(...) &typeid(__VA_ARGS__) == &typeid(D)
template<class T> concept Variable = IS_D(vr<int, 1>) && sizeof(T) > 0;
static_assert(Variable<int>);
template<class T> concept Outer = IS_D(outer<int, 2>) && sizeof(T) > 0;
static_assert(Outer<int>);
template<class T> concept Member = IS_D(S<int, 3>::r) && sizeof(T) > 0;
static_assert(Member<int>);
template<class T> concept Function = IS_D(fn<int, 4>()) && sizeof(T) > 0;
static_assert(Function<int>);
template<class T> requires (IS_D(vr<int, 5>)) constexpr bool constrained(T) { return true; }
static_assert(constrained(0));
static_assert(sizeof(int[IS_D(vr<int, 6>) ? 1 : -1]));
static_assert(sizeof(int[IS_D(outer<int, 7>) ? 1 : -1]));
static_assert(sizeof(int[IS_D(S<int, 8>::r) ? 1 : -1]));
static_assert(sizeof(int[IS_D(fn<int, 9>()) ? 1 : -1]));
decltype(static_cast<int (*)[IS_D(vr<int, 10>) ? 1 : -1]>(nullptr)) p;
template<class T> int f() { return sizeof(int[IS_D(vr<int, 11>) ? 1 : -1]) + sizeof(int[IS_D(vr<T, 12>) ? 1 : -1]); }
int i = f<int>();
