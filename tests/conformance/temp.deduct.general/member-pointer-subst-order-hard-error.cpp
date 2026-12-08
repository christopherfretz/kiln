// [temp.deduct.general]/8: substituting a member-pointer type substitutes
// the pointee before the class qualifier (clang TransformMemberPointerType),
// so a hard error in the pointee's parameter type triggers before SFINAE
// rejects a non-class qualifier `int::*` (WP-4477).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 13:19 error "static assertion failed due to requirement 'sizeof(int) == 0': hard"
//@ diag: 18:29 note "in instantiation of template class 'Hard<int>' requested here"
//@ diag: 27:9 note "while substituting explicitly-specified template arguments into function template 'g'"
//@ diag: 13:29 note "expression evaluates to '4 == 0'"
template <class T>
struct Hard {
    static_assert(sizeof(T) == 0, "hard");
    using type = int;
};

template <class T>
int g(int (T::*mp)(typename Hard<T>::type)) {
    return 1;
}

template <class T>
int g(...) {
    return 2;
}

int x = g<int>(nullptr);
