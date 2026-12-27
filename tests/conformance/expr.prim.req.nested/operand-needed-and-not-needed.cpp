// [temp.constr.op]/2, /3, [temp.constr.atomic]/3: the same atomic constraint is
// first the operand that is not checked and then one that is, and the reverse:
// what it names is instantiated where it is checked, and its value decides
// (WP-5599).
//@ expect: compile-ok
//@ std: c++20
namespace std {
class type_info {
  public:
    virtual ~type_info();
    bool operator==(const type_info &) const;
};
}
struct P { constexpr virtual ~P() {} };
struct D : P {};
inline constexpr D d;
inline constexpr P b;
template<class T, int N> constexpr const P &f() { if constexpr (N % 2) return d; else return b; }
template<class T, int N> constexpr bool g() { return N % 2; }
template<class T, int N> constexpr int h() noexcept(N % 2) { return N; }
template<class T, int N> constexpr bool v = N % 2;

// Not needed first, then needed; the value is true for an odd number.
static_assert(requires { requires true || &typeid(f<int, 1>()) == &typeid(D); });
static_assert(requires { requires &typeid(f<int, 1>()) == &typeid(D); });
static_assert(!requires { requires false && &typeid(f<int, 2>()) == &typeid(D); });
static_assert(!requires { requires &typeid(f<int, 2>()) == &typeid(D); });
static_assert(requires { requires true || g<int, 1>(); });
static_assert(requires { requires g<int, 1>(); });
static_assert(requires { requires true || g<int, 2>(); });
static_assert(!requires { requires g<int, 2>(); });
static_assert(requires { requires true || v<int, 1>; });
static_assert(requires { requires v<int, 1>; });

// Needed first.
static_assert(requires { requires &typeid(f<int, 3>()) == &typeid(D); });
static_assert(requires { requires true || &typeid(f<int, 3>()) == &typeid(D); });
static_assert(!requires { requires g<int, 4>(); });
static_assert(requires { requires true || g<int, 4>(); });

// Both in one constraint.
static_assert(requires { requires (true || g<int, 5>()) && g<int, 5>(); });
static_assert(requires { requires g<int, 7>() && (true || g<int, 7>()); });
static_assert(!requires { requires (true || g<int, 6>()) && g<int, 6>(); });

// Other operands in the same kind of atom.
static_assert(requires { requires sizeof(int[h<int, 9>()]) == 9 * sizeof(int); });
static_assert(!requires { requires sizeof(int[h<int, 9>()]) == 8 * sizeof(int); });
static_assert(requires { requires noexcept(h<int, 11>()); });
static_assert(!requires { requires noexcept(h<int, 12>()); });
static_assert(requires { requires h<int, 13>() == 13; });
static_assert(!requires { requires h<int, 13>() == 14; });

// The same in a requires-clause, a concept and a template.
template<class T> constexpr int clause(T) requires (true || &typeid(f<int, 21>()) == &typeid(D)) { return 1; }
static_assert(clause(0) == 1);
template<class T> constexpr int alone(T) requires (&typeid(f<int, 21>()) == &typeid(D)) { return 1; }
template<class T> constexpr int alone(T) requires (&typeid(f<int, 21>()) != &typeid(D)) { return 2; }
static_assert(alone(0) == 1);
template<class T> constexpr int other(T) requires (&typeid(f<int, 22>()) == &typeid(D)) { return 1; }
template<class T> constexpr int other(T) requires (&typeid(f<int, 22>()) != &typeid(D)) { return 2; }
static_assert(other(0) == 2);
template<class T> concept either = true || &typeid(f<T, 23>()) == &typeid(D);
template<class T> concept only = &typeid(f<T, 23>()) == &typeid(D);
template<class T> concept not_only = &typeid(f<T, 24>()) == &typeid(D);
static_assert(either<int> && only<int> && !not_only<int>);
template<class T> constexpr bool in_template() {
    static_assert(requires { requires true || &typeid(f<int, 31>()) == &typeid(D); });
    static_assert(requires { requires &typeid(f<int, 31>()) == &typeid(D); });
    static_assert(!requires { requires &typeid(f<T, 32>()) == &typeid(D); });
    static_assert(requires { requires sizeof(T) == 0 || g<int, 33>(); });
    static_assert(!requires { requires sizeof(T) == 0 || g<T, 34>(); });
    static_assert(requires { requires sizeof(int[h<T, 35>()]) == 35 * sizeof(int) && noexcept(h<T, 35>()); });
    return true;
}
static_assert(in_template<int>());
