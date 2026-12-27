// [temp.constr.op]/2, /3: the variables that an operand names which is not
// checked are not instantiated either, as in clang. GCC instantiates the
// initializer of a variable specialization named in a nested requirement
// outside a template; in the other places it does not (WP-5599).
//@ expect: compile-ok
//@ std: c++20
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); };
template<class T> concept yes = sizeof(T) >= 1;
template<class T> concept no = sizeof(T) == 0;
template<class T> constexpr bool v = T::none;
template<class T> struct A { static constexpr bool i = T::none; };
template<class T> const P &r = T::none;

static_assert(requires { requires true || v<int>; });
static_assert(requires { requires true || A<int>::i; });
static_assert(!requires { requires false && v<int>; });
static_assert(requires { requires (true || &typeid(r<int>) != nullptr); });

template<class T> constexpr bool in_template() {
    static_assert(requires { requires yes<T> || v<int>; });
    static_assert(requires { requires yes<T> || A<T>::i; });
    static_assert(!requires { requires no<T> && v<int>; });
    static_assert(requires { requires yes<T> || &typeid(r<int>) != nullptr; });
    return true;
}
static_assert(in_template<int>());

template<class T> concept or_typeid = true || &typeid(r<int>) != nullptr;
template<class T> constexpr int clause(T) requires (true || &typeid(r<int>) != nullptr) { return 1; }
static_assert(or_typeid<int> && clause(0) == 1);
