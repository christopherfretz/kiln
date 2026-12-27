// [temp.inst]/12, [temp.res.general]/6: a function that a template names here
// without depending on its parameters is instantiated where the template is
// defined, as in clang. g++ waits for an instantiation of the template and
// accepts this file (docs/status/deviations.md).
//@ std: c++20
//@ expect: compile-fail
//@ diag: 32:19 error "static assertion failed due to requirement 'sizeof(int) == 100'"
//@ diag: 36:34 note "in instantiation of function template specialization 'bad<int, 0>' requested here"
//@ diag: 32:29 note "expression evaluates to '4 == 100'"
//@ diag: 32:19 error "static assertion failed due to requirement 'sizeof(int) == 100'"
//@ diag: 38:37 note "in instantiation of function template specialization 'bad<int, 1>' requested here"
//@ diag: 32:29 note "expression evaluates to '4 == 100'"
//@ diag: 32:19 error "static assertion failed due to requirement 'sizeof(int) == 100'"
//@ diag: 41:48 note "in instantiation of function template specialization 'bad<int, 2>' requested here"
//@ diag: 32:29 note "expression evaluates to '4 == 100'"
//@ diag: 32:19 error "static assertion failed due to requirement 'sizeof(int) == 100'"
//@ diag: 43:41 note "in instantiation of function template specialization 'bad<int, 3>' requested here"
//@ diag: 32:29 note "expression evaluates to '4 == 100'"
//@ diag: 32:19 error "static assertion failed due to requirement 'sizeof(int) == 100'"
//@ diag: 44:44 note "in instantiation of function template specialization 'bad<int, 4>' requested here"
//@ diag: 32:29 note "expression evaluates to '4 == 100'"
//@ diag: 32:19 error "static assertion failed due to requirement 'sizeof(int) == 100'"
//@ diag: 45:34 note "in instantiation of function template specialization 'bad<int, 5>' requested here"
//@ diag: 32:29 note "expression evaluates to '4 == 100'"
//@ diag: 32:19 error "static assertion failed due to requirement 'sizeof(int) == 100'"
//@ diag: 46:27 note "in instantiation of function template specialization 'bad<int, 6>' requested here"
//@ diag: 32:29 note "expression evaluates to '4 == 100'"
//@ diag: 32:19 error "static assertion failed due to requirement 'sizeof(int) == 100'"
//@ diag: 47:27 note "in instantiation of function template specialization 'bad<int, 7>' requested here"
//@ diag: 32:29 note "expression evaluates to '4 == 100'"
template<class T, int N> constexpr int bad() {
    static_assert(sizeof(T) == 100);
    return 0;
}

template<class T> int variable = bad<int, 0>();
template<class T> int partial = 1;
template<class T> int partial<T*> = bad<int, 1>();
struct Members {
    template<class T> static int member;
    template<class T> void function(T, int m = bad<int, 2>()) {}
};
template<class T> int Members::member = bad<int, 3>();
template<class T> void function(T, int m = bad<int, 4>()) {}
auto lambda = [](auto p, int m = bad<int, 5>()) {};
template<class T, int N = bad<int, 6>()> void head(T) {}
template<class T, int N = bad<int, 7>()> struct Class {};
