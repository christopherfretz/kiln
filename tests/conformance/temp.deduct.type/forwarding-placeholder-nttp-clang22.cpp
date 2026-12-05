// Clang 22 compares both reference constructors when deduction reads a
// template-id's argument type.
//@ std: c++20
//@ requires: clang>=22
//@ expect: compile-fail
//@ strict-diags
//@ diag: 13:15 error "no matching function for call to 'deduced'"
//@ diag: 12:37 note "candidate template ignored: could not match 'auto &&' against 'int &'"

int value;
template<auto&& Ref> struct Forward {};
template<auto&& Ref> constexpr bool deduced(Forward<Ref>);
static_assert(deduced(Forward<value>{}));

template<class> struct Select;
template<auto&& Ref> struct Select<Forward<Ref>> { using Type = decltype(Ref); };
template<class T> concept HasType = requires { typename Select<T>::Type; };
static_assert(!HasType<Forward<value>>);
