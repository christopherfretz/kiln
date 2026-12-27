// [expr.typeid]/3-4, [temp.inst]/4: a `typeid` whose operand is not a glvalue
// of polymorphic class type, one that is itself in an unevaluated operand and
// one in a constraint that is not checked evaluate nothing, so the variable
// named there is not instantiated: its initializer is ill-formed (WP-5599).
//@ expect: compile-ok
//@ std: c++20
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { constexpr virtual ~P() {} };
template<class T, int N> constexpr const P &v = T::none;
template<class T, int N> constexpr int i = T::none;
template<class T, int N> struct A { static constexpr const P &r = T::none; };

static_assert(&typeid(i<int, 1>) == &typeid(int));
static_assert(requires { requires &typeid(i<int, 2>) == &typeid(int); });
template<class T> concept C1 = &typeid(i<int, 3>) == &typeid(int) && sizeof(T) > 0;
static_assert(C1<int>);
constexpr auto n1 = sizeof(int[&typeid(i<int, 4>) == &typeid(int) ? 1 : -1]);

static_assert(sizeof(typeid(v<int, 11>)) > 0);
static_assert(noexcept(sizeof(typeid(A<int, 12>::r))));
static_assert(requires { typeid(v<int, 13>); });
static_assert(requires { requires sizeof(typeid(v<int, 14>)) > 0; });
template<class T> concept C2 = sizeof(typeid(A<int, 15>::r)) > 0 && sizeof(T) > 0;
static_assert(C2<int>);
constexpr auto n2 = sizeof(int[sizeof(typeid(v<int, 16>)) > 0 ? 1 : -1]);
template<class T> int f() { return sizeof(typeid(v<int, 17>)) + sizeof(typeid(v<T, 18>)); }
int r = f<int>();

template<class T> concept C3 = &typeid(v<int, 21>) != nullptr && sizeof(T) > 0;
template<class T> requires (&typeid(v<int, 22>) != nullptr) void h(T);
