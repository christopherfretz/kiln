// A placeholder's type-constraint keeps its constant arguments as they are
// written. They are converted when the type is deduced, with the errors of a
// template argument there. `C<1> auto` written twice is one type, so the
// second definition is an error; `C<2 - 1> auto` is another type, so there
// are two templates and the call is ambiguous. clang 19 and 22 agree; GCC
// takes the last two for one template (WP-6030).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 27:3 error "non-type template argument evaluates to 5000000000, which cannot be narrowed to type 'int'"
//@ diag: 27:1 error "deduced type 'int' does not satisfy 'C<size<char>() * 5000000000L>'"
//@ diag: 23:39 note "because 'sizeof(int) >= 705032704' (4 >= 705032704) evaluated to false"
//@ diag: 28:3 error "non-type template argument is not a constant expression"
//@ diag: 25:45 note "subexpression not valid in a constant expression"
//@ diag: 28:3 note "in call to 'thrown<int>()'"
//@ diag: 29:1 error "deduced type 'int' does not satisfy 'C<8>'"
//@ diag: 23:39 note "because 'sizeof(int) >= 8' (4 >= 8) evaluated to false"
//@ diag: 32:30 error "redefinition of 'redefined'"
//@ diag: 31:30 note "previous definition is here"
//@ diag: 36:17 error "call to 'spelling' is ambiguous"
//@ diag: 34:30 note "candidate function [with T = int]"
//@ diag: 35:34 note "candidate function [with T = int]"
template <class T, int N> concept C = sizeof(T) >= N;
template <class T> constexpr int size() { return sizeof(T); }
template <class T> constexpr int thrown() { throw 1; return 1; }

C<size<char>() * 5000000000> auto narrow = 1;
C<thrown<int>()> auto constant = 1;
C<8> auto unsatisfied = 1;

template <class T> C<1> auto redefined(T) { return 1; }
template <class T> C<1> auto redefined(T) { return 2; }

template <class T> C<1> auto spelling(T) { return 1; }
template <class T> C<2 - 1> auto spelling(T) { return 2; }
int ambiguous = spelling(1);
