// [temp.constr.op], [temp.constr.atomic]/3: what a checked atomic constraint
// names is needed for constant evaluation, all of it: `||` inside an atomic
// constraint does not make its second operand unneeded, nor does `?:` (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 28:54 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 31:41 note "in instantiation of function template specialization 'f<int, 1>' requested here"
//@ diag: 28:54 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 32:50 note "in instantiation of function template specialization 'f<int, 2>' requested here"
//@ diag: 28:54 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 33:49 note "in instantiation of function template specialization 'f<int, 3>' requested here"
//@ diag: 28:54 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 34:54 note "in instantiation of function template specialization 'f<int, 4>' requested here"
//@ diag: 28:54 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 35:52 note "in instantiation of function template specialization 'f<int, 5>' requested here"
//@ diag: 28:54 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 36:53 note "in instantiation of function template specialization 'f<int, 6>' requested here"
//@ diag: 28:54 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 37:77 note "in instantiation of function template specialization 'f<int, 7>' requested here"
//@ diag: 28:54 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 38:78 note "in instantiation of function template specialization 'f<int, 8>' requested here"
//@ diag: 28:54 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 41:81 note "in instantiation of function template specialization 'f<int, 9>' requested here"
//@ diag: 28:54 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 43:68 note "in instantiation of function template specialization 'f<int, 10>' requested here"
template<class T> concept yes = sizeof(T) >= 1;
template<class T> concept no = sizeof(T) == 0;
template<class T, int N> constexpr bool f() { return T::none; }
template<class T> constexpr bool g() { return true; }

constexpr bool a1 = requires { requires f<int, 1>() || true; };
constexpr bool a2 = requires { requires false || f<int, 2>(); };
constexpr bool a3 = requires { requires true && f<int, 3>(); };
constexpr bool a4 = requires { requires bool(true || f<int, 4>()); };
constexpr bool a5 = requires { requires !(false && f<int, 5>()); };
constexpr bool a6 = requires { requires g<int>() && f<int, 6>(); };
template<class T> constexpr bool h1() { return requires { requires no<T> || f<int, 7>(); }; }
template<class T> constexpr bool h2() { return requires { requires yes<T> && f<T, 8>(); }; }
constexpr bool a7 = h1<int>();
constexpr bool a8 = h2<int>();
template<class T> concept conditional = requires { requires (true ? true : bool(f<T, 9>())); };
constexpr bool a9 = conditional<int>;
template<class T> concept negated = requires { requires !(false && f<T, 10>()); };
constexpr bool a10 = negated<int>;
