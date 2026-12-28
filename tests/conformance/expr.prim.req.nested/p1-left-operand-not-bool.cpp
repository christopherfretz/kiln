// [expr.prim.req.nested]/1, [temp.constr.atomic]/3: an operand that is checked
// has type `bool`; of another type it decides nothing, whatever stands behind
// it (WP-5771).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 11:53 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 13:54 error "atomic constraint must be of type 'bool' (found 'int')"
struct X {};
template <class T> constexpr int one() { return 1; }
template <class T> constexpr int zero() { return 0; }
template <class T> concept Or = requires { requires one<T>() || (sizeof(T) > 0); };
static_assert(Or<X>);
template <class T> concept And = requires { requires zero<T>() && (sizeof(T) > 0); };
static_assert(!And<X>);
