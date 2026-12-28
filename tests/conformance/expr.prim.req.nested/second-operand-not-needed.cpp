// [temp.constr.op]/2, /3: the second operand of a disjunction or conjunction
// is not checked if the first decides, so nothing it names is needed for
// constant evaluation and its ill-formed specializations are not instantiated,
// in a nested requirement as in any other constraint (WP-5599).
//@ expect: compile-ok
//@ std: c++20
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); };
template<class T> concept yes = sizeof(T) >= 1;
template<class T> concept no = sizeof(T) == 0;
template<class T> constexpr bool yes_v = true;
template<class T> constexpr bool no_v = false;
template<class T> constexpr bool f() { return T::none; }
template<class T> const P &p() { return T::none; }
template<class T> constexpr int bad() { return T::none; }
const P &g(int);

static_assert(requires { requires true || f<int>(); });
static_assert(!requires { requires false && f<int>(); });
static_assert(requires { requires (true || f<int>()) && true; });
static_assert(requires { requires true || (f<int>() && true); });
static_assert(requires { requires true || false || f<int>(); });
static_assert(requires { requires false || true || f<int>(); });
static_assert(requires { requires (false && f<int>()) || true; });
static_assert(requires { requires yes_v<int> || f<int>(); });
static_assert(requires { requires true || &typeid(p<int>()) != nullptr; });

static_assert(requires { requires true || bool(bad<int>()); });
static_assert(requires { requires ((true) || (bool(bad<int>()))); });
static_assert(requires { requires true || (false && bool(bad<int>())); });
static_assert(requires { requires true || !(true || bool(bad<int>())); });

// The first operand is dependent: nothing is known where it is written.
template<class T> constexpr bool never_or() { return requires { requires yes<T> || f<int>(); }; }
template<class T> constexpr bool never_and() { return requires { requires no<T> && f<int>(); }; }
template<class T> constexpr bool never_value() { return requires { requires no_v<T> || f<int>(); }; }

template<class T> concept nested_or = requires { requires true || bool(bad<T>()); };
template<class T> concept nested_and = requires { requires false && bool(bad<T>()); };
template<class T> concept nested_typeid = requires { requires true || &typeid(g(bad<T>())) != nullptr; };
template<class T> concept nested_typeid_int = requires { requires true || &typeid(g(bad<int>())) != nullptr; };
template<class T> concept nested_dep = requires { requires yes<T> || bool(bad<T>()); };
static_assert(nested_or<int> && !nested_and<int> && nested_typeid<int> && nested_typeid_int<int> && nested_dep<int>);

template<class T> constexpr bool in_template() {
    static_assert(requires { requires true || f<int>(); });
    static_assert(requires { requires true || f<T>(); });
    static_assert(requires { requires yes<T> || f<int>(); });
    static_assert(requires { requires yes_v<T> || f<T>(); });
    static_assert(!requires { requires no<T> && f<int>(); });
    static_assert(requires { requires !no_v<T> || f<int>() || f<T>(); });
    static_assert(requires(T t) { requires sizeof(t) == sizeof(int) || f<T>(); });
    static_assert(requires { requires yes<T> || &typeid(p<int>()) != nullptr; });
    static_assert(requires { requires yes<T> || &typeid(p<T>()) != nullptr; });
    return [](auto x) { return requires { requires yes<T> || f<decltype(x)>(); }; }(1);
}
static_assert(in_template<int>());

template<class T> concept or_plain = true || f<int>();
template<class T> concept or_typeid = true || &typeid(p<int>()) != nullptr;
template<class T> concept or_dep = yes<T> || f<int>();
template<class T> concept and_dep = no<T> && f<int>();
template<class T> concept or_nested = requires { requires yes<T> || f<int>(); };
static_assert(or_plain<int> && or_typeid<int> && or_dep<int> && !and_dep<int> && or_nested<int>);

template<class T> requires (yes<T> || f<int>()) constexpr int clause(T) { return 1; }
template<class T> constexpr int trailing(T) requires (true || &typeid(p<int>()) != nullptr) { return 1; }
template<class T> requires (no<T> && f<int>()) constexpr int two(T) { return 1; }
template<class T> constexpr int two(T) { return 2; }
constexpr int placeholder(or_dep auto) { return 1; }
static_assert(clause(0) == 1 && trailing(0) == 1 && two(0) == 2 && placeholder(0) == 1);

template<class T> struct S { static constexpr int n = 0; };
template<class T> requires (yes<T> || f<int>()) struct S<T *> { static constexpr int n = 1; };
template<class T> requires (no<T> && f<int>()) struct S<T &> { static constexpr int n = 1; };
static_assert(S<int *>::n == 1 && S<int &>::n == 0);
