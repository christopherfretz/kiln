// The limit of nothrow-trait-deeper-error.cpp, by what stands between the
// exception specification or initializer and the error: whatever is
// substituted or instantiated there outlives the trait and would keep an
// answer that rests on the error, so the error is diagnosed at the
// template's definition, as clang 22 and 19 do. g++ 14 and 16.1 accept the
// program: no diagnostic is required while `f` has no instantiation
// ([temp.res.general]/6; docs/status/deviations.md, WP-5832).
//@ std: c++20
//@ expect: compile-fail
//@ skip(gcc): g++ accepts, see above
//@ strict-diags
//@ diag: 71:44 error "invalid application of 'sizeof' to an incomplete type 'Later'"
//@ diag: 76:66 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 77:50 note "in instantiation of static data member 'class_template::W<Later>::v' requested here"
//@ diag: 78:21 note "in instantiation of exception specification for 'P' requested here"
//@ diag: 79:37 note "in evaluation of exception specification for 'class_template::Z::Z' needed here"
//@ diag: 70:8 note "forward declaration of 'Later'"
//@ diag: 71:44 error "invalid application of 'sizeof' to an incomplete type 'L2'"
//@ diag: 83:48 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 84:39 note "in instantiation of variable template specialization 'variable_template::v<L2>' requested here"
//@ diag: 84:27 note "in instantiation of default member initializer 'variable_template::P<L2>::k' requested here"
//@ diag: 85:18 note "in evaluation of exception specification for 'variable_template::P<L2>::P' needed here"
//@ diag: 86:37 note "in evaluation of exception specification for 'variable_template::Z::Z' needed here"
//@ diag: 81:8 note "forward declaration of 'L2'"
//@ diag: 71:44 error "invalid application of 'sizeof' to an incomplete type 'L3'"
//@ diag: 90:41 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 90:32 note "while substituting template arguments into constraint expression here"
//@ diag: 91:44 note "while checking the satisfaction of concept"
//@ diag: 92:18 note "in instantiation of exception specification for 'P' requested here"
//@ diag: 93:37 note "in evaluation of exception specification for 'concepts::Z::Z' needed here"
//@ diag: 88:8 note "forward declaration of 'L3'"
//@ diag: 71:44 error "invalid application of 'sizeof' to an incomplete type 'L4'"
//@ diag: 98:44 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 99:53 note "while substituting explicitly-specified template arguments into function template 'g' "
//@ diag: 100:18 note "in instantiation of exception specification for 'P' requested here"
//@ diag: 101:37 note "in evaluation of exception specification for 'signature::Z::Z' needed here"
//@ diag: 95:8 note "forward declaration of 'L4'"
//@ diag: 71:44 error "invalid application of 'sizeof' to an incomplete type 'L5'"
//@ diag: 105:64 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 105:42 note "while substituting into a lambda expression here"
//@ diag: 105:27 note "in instantiation of default member initializer 'lambda::P<L5>::k' requested here"
//@ diag: 106:18 note "in evaluation of exception specification for 'lambda::P<L5>::P' needed here"
//@ diag: 107:37 note "in evaluation of exception specification for 'lambda::Z::Z' needed here"
//@ diag: 103:8 note "forward declaration of 'L5'"
//@ diag: 71:44 error "invalid application of 'sizeof' to an incomplete type 'L6'"
//@ diag: 111:77 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 111:55 note "while substituting into a lambda expression here"
//@ diag: 112:18 note "in instantiation of exception specification for 'P' requested here"
//@ diag: 113:37 note "in evaluation of exception specification for 'generic_lambda::Z::Z' needed here"
//@ diag: 109:8 note "forward declaration of 'L6'"
//@ diag: 71:44 error "invalid application of 'sizeof' to an incomplete type 'L7'"
//@ diag: 117:55 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 118:44 note "in instantiation of default function argument expression for 'g<L7>' required here"
//@ diag: 119:18 note "in instantiation of exception specification for 'P' requested here"
//@ diag: 120:37 note "in evaluation of exception specification for 'default_argument::Z::Z' needed here"
//@ diag: 115:8 note "forward declaration of 'L7'"
//@ diag: 71:44 error "invalid application of 'sizeof' to an incomplete type 'L8'"
//@ diag: 124:38 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 124:62 note "in instantiation of default argument for"
//@ diag: 125:44 note "while substituting deduced template arguments into function template 'g' [with U = L8, B = (no value)]"
//@ diag: 126:18 note "in instantiation of exception specification for 'P' requested here"
//@ diag: 127:37 note "in evaluation of exception specification for 'default_template_argument::Z::Z' needed here"
//@ diag: 122:8 note "forward declaration of 'L8'"
//@ diag: 71:44 error "invalid application of 'sizeof' to an incomplete type 'L9'"
//@ diag: 131:57 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 132:44 note "in instantiation of function template specialization 'return_type::g<L9>' requested here"
//@ diag: 133:18 note "in instantiation of exception specification for 'P' requested here"
//@ diag: 134:37 note "in evaluation of exception specification for 'return_type::Z::Z' needed here"
//@ diag: 129:8 note "forward declaration of 'L9'"
struct Later;
template <class U> struct Q { Q() noexcept(sizeof(U) == 4) {} };
template <class T> int use(T);
// One namespace each: what is substituted or instantiated between the
// trait's computation and the error.
namespace class_template {
template <class U> struct W { static constexpr bool v = noexcept(Q<U>()); };
template <class U> struct P { P() noexcept(W<U>::v) {} };
struct Z { P<Later> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L2;
namespace variable_template {
template <class U> constexpr bool v = noexcept(Q<U>());
template <class U> struct P { int k = v<U>; };
struct Z { P<L2> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L3;
namespace concepts {
template <class U> concept C = noexcept(Q<U>());
template <class U> struct P { P() noexcept(C<U>) {} };
struct Z { P<L3> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L4;
namespace signature {
template <bool B> struct bool_ { static constexpr bool value = B; };
template <class U, class T> bool_<noexcept(Q<U>())> g(T);
template <class U> struct P { P() noexcept(decltype(g<U>(0))::value) {} };
struct Z { P<L4> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L5;
namespace lambda {
template <class U> struct P { int k = [] { return int(noexcept(Q<U>())); }(); };
struct Z { P<L5> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L6;
namespace generic_lambda {
template <class U> struct P { P() noexcept([](auto x) { return x + noexcept(Q<U>()); }(1)) {} };
struct Z { P<L6> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L7;
namespace default_argument {
template <class U> constexpr bool g(bool b = noexcept(Q<U>())) { return b; }
template <class U> struct P { P() noexcept(g<U>()) {} };
struct Z { P<L7> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L8;
namespace default_template_argument {
template <class U, bool B = noexcept(Q<U>())> constexpr bool g() { return B; }
template <class U> struct P { P() noexcept(g<U>()) {} };
struct Z { P<L8> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L9;
namespace return_type {
template <class U> constexpr auto g() { return noexcept(Q<U>()); }
template <class U> struct P { P() noexcept(g<U>()) {} };
struct Z { P<L9> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct Later { int i; };
struct L2 { int i; };
struct L3 { int i; };
struct L4 { int i; };
struct L5 { int i; };
struct L6 { int i; };
struct L7 { int i; };
struct L8 { int i; };
struct L9 { int i; };
