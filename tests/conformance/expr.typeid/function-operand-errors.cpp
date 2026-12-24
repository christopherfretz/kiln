// [expr.typeid]/3, [temp.constr.atomic]/3: a `typeid` whose operand is a call
// that returns a polymorphic glvalue evaluates the call, so an atomic
// constraint with one is not a constant expression if the function is not
// constexpr, and the program is ill-formed if the atom is checked. It is
// checked also where the same atom was a second operand that was not (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 17:59 error "substitution into constraint expression resulted in a non-constant expression"
//@ diag: 20:29 error "no matching function for call to 'alone'"
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); };
template<class T> const P &f() { return T::none; }

template<class T> constexpr int either(T) requires (true || &typeid(f<int>()) != nullptr) { return 1; }
constexpr int a = either(0);
template<class T>
constexpr int alone(T) requires                          (&typeid(f<int>()) != nullptr) {
    return 1;
}
constexpr int c =           alone(0);
