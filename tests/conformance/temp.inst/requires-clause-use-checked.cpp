// [temp.inst]/5, [temp.constr.atomic]/3: the check of a constraint
// instantiates the functions its expression names.
//@ std: c++20
//@ expect: compile-fail
//@ diag: 16:19 error "static assertion failed due to requirement 'sizeof(int) == 100'"
//@ diag: 20:29 note "in instantiation of function template specialization 'bad<int, 0>' requested here"
//@ diag: 20:29 note "while substituting template arguments into constraint expression here"
//@ diag: 23:1 note "while checking constraint satisfaction for template 'Class<int>' required here"
//@ diag: 16:29 note "expression evaluates to '4 == 100'"
//@ diag: 16:19 error "static assertion failed due to requirement 'sizeof(int) == 100'"
//@ diag: 21:29 note "in instantiation of function template specialization 'bad<int, 1>' requested here"
//@ diag: 21:29 note "while substituting template arguments into constraint expression here"
//@ diag: 24:13 note "while checking constraint satisfaction for template 'variable<int>' required here"
//@ diag: 16:29 note "expression evaluates to '4 == 100'"
template<class T, int N> constexpr int bad() {
    static_assert(sizeof(T) == 100);
    return 0;
}

template<class T> requires (bad<int, 0>() == 0) struct Class {};
template<class T> requires (bad<int, 1>() == 0) int variable = 1;

Class<int> object;
int value = variable<int>;
