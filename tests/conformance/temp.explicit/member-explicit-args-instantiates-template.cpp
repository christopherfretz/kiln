// [temp.explicit]/4, [temp.deduct.decl]: an explicit instantiation of a member
// function with an explicit template-argument-list (including empty `<>`)
// bypasses any matching non-template member and instantiates the member
// function template specialization (including for `operator=`, both in a
// non-template class and in a class template specialization). WP-4858.
//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 27:23 error "static assertion failed due to requirement 'sizeof(int) == 0': op_eq_explicit"
//@ diag: 32:16 note "in instantiation of function template specialization 'B::operator=<int>' requested here"
//@ diag: 27:33 note "expression evaluates to '4 == 0'"
//@ diag: 27:23 error "static assertion failed due to requirement 'sizeof(long) == 0': op_eq_explicit"
//@ diag: 33:16 note "in instantiation of function template specialization 'B::operator=<long>' requested here"
//@ diag: 27:33 note "expression evaluates to '8 == 0'"
//@ diag: 38:23 error "static assertion failed due to requirement 'sizeof(short) == 0': op_eq_undeduced"
//@ diag: 42:18 note "in instantiation of function template specialization 'B2::operator=<short, int>' requested here"
//@ diag: 38:33 note "expression evaluates to '2 == 0'"
//@ diag: 48:23 error "static assertion failed due to requirement 'sizeof(int) == 0': ct_op_eq_explicit"
//@ diag: 53:26 note "in instantiation of function template specialization 'C<int>::operator=<int>' requested here"
//@ diag: 48:33 note "expression evaluates to '4 == 0'"

struct B {
    B& operator=(int) { return *this; }
    B& operator=(long) { return *this; }
    template <class T> B& operator=(T) {
        static_assert(sizeof(T) == 0, "op_eq_explicit");
        return *this;
    }
};

template B& B::operator=<int>(int);
template B& B::operator=<>(long);

struct B2 {
    B2& operator=(int) { return *this; }
    template <class U, class T> B2& operator=(T) {
        static_assert(sizeof(U) == 0, "op_eq_undeduced");
        return *this;
    }
};
template B2& B2::operator=<short>(int);

template <class U>
struct C {
    C& operator=(int) { return *this; }
    template <class T> C& operator=(T) {
        static_assert(sizeof(T) == 0, "ct_op_eq_explicit");
        return *this;
    }
};

template C<int>& C<int>::operator=<int>(int);
