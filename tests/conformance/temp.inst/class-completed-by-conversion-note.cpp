// Overload resolution completes a class template
// specialization when a conversion depends on it. The notes of an error in
// its definition name the operand that is converted: where it begins for the
// operand's own class and a list, where its operator is for the target.
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 48:45 error "static assertion failed due to requirement 'sizeof(char) == 0'"
//@ diag: 54:17 note "in instantiation of template class 'K<char>' requested here"
//@ diag: 48:55 note "expression evaluates to '1 == 0'"
//@ diag: 48:45 error "static assertion failed due to requirement 'sizeof(short) == 0'"
//@ diag: 57:19 note "in instantiation of template class 'K<short>' requested here"
//@ diag: 48:55 note "expression evaluates to '2 == 0'"
//@ diag: 48:45 error "static assertion failed due to requirement 'sizeof(int) == 0'"
//@ diag: 60:19 note "in instantiation of template class 'K<int>' requested here"
//@ diag: 48:55 note "expression evaluates to '4 == 0'"
//@ diag: 48:45 error "static assertion failed due to requirement 'sizeof(long) == 0'"
//@ diag: 63:16 note "in instantiation of template class 'K<long>' requested here"
//@ diag: 48:55 note "expression evaluates to '8 == 0'"
//@ diag: 48:45 error "static assertion failed due to requirement 'sizeof(bool) == 0'"
//@ diag: 67:15 note "in instantiation of template class 'K<bool>' requested here"
//@ diag: 48:55 note "expression evaluates to '1 == 0'"
//@ diag: 67:15 warning "braces around scalar initializer"
//@ diag: 48:45 error "static assertion failed due to requirement 'sizeof(float) == 0'"
//@ diag: 71:16 note "in instantiation of template class 'K<float>' requested here"
//@ diag: 48:55 note "expression evaluates to '4 == 0'"
//@ diag: 48:45 error "static assertion failed due to requirement 'sizeof(double) == 0'"
//@ diag: 73:16 note "in instantiation of template class 'K<double>' requested here"
//@ diag: 48:55 note "expression evaluates to '8 == 0'"
//@ diag: 48:45 error "static assertion failed due to requirement 'sizeof(char *) == 0'"
//@ diag: 75:6 note "in instantiation of template class 'K<char *>' requested here"
//@ diag: 48:55 note "expression evaluates to '8 == 0'"
//@ diag: 48:45 error "static assertion failed due to requirement 'sizeof(short *) == 0'"
//@ diag: 77:10 note "in instantiation of template class 'K<short *>' requested here"
//@ diag: 48:55 note "expression evaluates to '8 == 0'"
//@ diag: 77:5 error "no viable conversion from 'K<short *>' to 'int'"
//@ diag: 48:45 error "static assertion failed due to requirement 'sizeof(int *) == 0'"
//@ diag: 79:28 note "in instantiation of template class 'K<int *>' requested here"
//@ diag: 48:55 note "expression evaluates to '8 == 0'"
//@ diag: 79:11 error "cannot convert 'K<int *>' to 'int' without a conversion operator"
//@ diag: 80:56 error "static assertion failed due to requirement 'sizeof(int) == 0'"
//@ diag: 83:18 note "in instantiation of member class 'O<int>::I' requested here"
//@ diag: 80:66 note "expression evaluates to '4 == 0'"
//@ diag: 48:45 error "static assertion failed due to requirement 'sizeof(long *) == 0'"
//@ diag: 86:50 note "in instantiation of template class 'K<long *>' requested here"
//@ diag: 87:11 note "in instantiation of function template specialization 'outer<int>' requested here"
//@ diag: 48:55 note "expression evaluates to '8 == 0'"
template <class T> struct K { static_assert(sizeof(T) == 0); };
struct E { int v; E f(); };
E operator+(E, E);
E e;
int target(...);
int target(const K<char> &);
int t1 = target(E{1});
int binary(...);
int binary(const K<short> &);
int t2 = binary(e + e);
int member(...);
int member(const K<int> &);
int t3 = member(e.f());
int value(...);
int value(K<long>);
int t4 = value(e);
int list(...);
int list(K<bool>);
int list(int);
int t5 = list({1});
int empty(...);
int empty(const K<float> &);
int empty(int);
int t6 = empty({});
struct M { int m(...); int m(const K<double> &); } m;
int t7 = m.m(1 + 2);
struct C { C(...); C(const K<char *> &); };
C t8(7);
extern K<short *> &source;
int t9 = source;
extern K<int *> &cast;
int t10 = static_cast<int>(cast);
template <class T> struct O { struct I { static_assert(sizeof(T) == 0); }; };
int nested(...);
int nested(const O<int>::I &);
int t11 = nested(3);
int inner(...);
int inner(const K<long *> &);
template <class X> int outer(X x) { return inner(x); }
int t12 = outer(3);
