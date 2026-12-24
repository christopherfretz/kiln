// nothrow-trait-held-error.cpp once each template is instantiated: the
// error is diagnosed there, once per class, whichever use comes first, and
// a use outside a template after the held one diagnoses it too (WP-5832).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang diagnoses the error at the template's definition
//@ diag: 74:53 error "no member named 'nope' in 'variable::Own'"
//@ diag: 89:1 note "in instantiation of exception specification for 'Spec' requested here"
//@ diag: 78:24 note "expanded from macro 'CLASSES'"
//@ diag: 90:39 note "in evaluation of exception specification for 'variable::S::S' needed here"
//@ diag: 91:10 note "in instantiation of variable template specialization 'variable::v<int>' requested here"
//@ diag: 74:53 error "no member named 'nope' in 'concepts::Own'"
//@ diag: 94:1 note "in instantiation of exception specification for 'Spec' requested here"
//@ diag: 78:24 note "expanded from macro 'CLASSES'"
//@ diag: 95:32 note "in evaluation of exception specification for 'concepts::S::S' needed here"
//@ diag: 95:32 note "while substituting template arguments into constraint expression here"
//@ diag: 96:10 note "while checking the satisfaction of concept 'concepts::C<int>' requested here"
//@ diag: 75:45 error "no member named 'nope' in 'clause::Own'"
//@ diag: 75:27 note "in instantiation of default member initializer 'Init<clause::Own>::i' requested here"
//@ diag: 99:1 note "in evaluation of exception specification for 'Init<clause::Own>::Init' needed here"
//@ diag: 79:24 note "expanded from macro 'CLASSES'"
//@ diag: 100:29 note "in evaluation of exception specification for 'clause::I::I' needed here"
//@ diag: 100:29 note "while substituting template arguments into constraint expression here"
//@ diag: 102:9 note "while checking constraint satisfaction for template 'clause::f<int>' required here"
//@ diag: 74:53 error "no member named 'nope' in 'argument::Own'"
//@ diag: 105:1 note "in instantiation of exception specification for 'Spec' requested here"
//@ diag: 78:24 note "expanded from macro 'CLASSES'"
//@ diag: 106:29 note "in evaluation of exception specification for 'argument::S::S' needed here"
//@ diag: 106:64 note "in instantiation of default argument for 'argument::f<int>' required here"
//@ diag: 107:9 note "while substituting deduced template arguments into function template 'f' [with T = int, B = (no value)]"
//@ diag: 74:53 error "no member named 'nope' in 'initializer::Own'"
//@ diag: 110:1 note "in instantiation of exception specification for 'Spec' requested here"
//@ diag: 78:24 note "expanded from macro 'CLASSES'"
//@ diag: 111:40 note "in evaluation of exception specification for 'initializer::S::S' needed here"
//@ diag: 112:8 note "in evaluation of exception specification for 'initializer::A<int>::A' needed here"
//@ diag: 111:27 note "in instantiation of default member initializer 'initializer::A<int>::b' requested here"
//@ diag: 75:45 error "no member named 'nope' in 'lambda::Own'"
//@ diag: 75:27 note "in instantiation of default member initializer 'Init<lambda::Own>::i' requested here"
//@ diag: 115:1 note "in evaluation of exception specification for 'Init<lambda::Own>::Init' needed here"
//@ diag: 79:24 note "expanded from macro 'CLASSES'"
//@ diag: 116:28 note "in evaluation of exception specification for 'lambda::I::I' needed here"
//@ diag: 117:11 note "in instantiation of function template specialization 'lambda::(lambda)::operator()<int>' requested here"
//@ diag: 74:53 error "no member named 'nope' in 'outside::Own'"
//@ diag: 130:1 note "in instantiation of exception specification for 'Spec' requested here"
//@ diag: 78:24 note "expanded from macro 'CLASSES'"
//@ diag: 133:19 note "in evaluation of exception specification for 'outside::S::S' needed here"
//@ diag: 75:45 error "no member named 'nope' in 'outside::Own'"
//@ diag: 75:27 note "in instantiation of default member initializer 'Init<outside::Own>::i' requested here"
//@ diag: 130:1 note "in evaluation of exception specification for 'Init<outside::Own>::Init' needed here"
//@ diag: 79:24 note "expanded from macro 'CLASSES'"
//@ diag: 134:3 note "in evaluation of exception specification for 'outside::I::I' needed here"
//@ diag: 74:53 error "no member named 'nope' in 'function::Own'"
//@ diag: 83:1 note "in instantiation of exception specification for 'Spec' requested here"
//@ diag: 78:24 note "expanded from macro 'CLASSES'"
//@ diag: 84:37 note "in evaluation of exception specification for 'function::S::S' needed here"
//@ diag: 86:9 note "in instantiation of function template specialization 'function::f<int>' requested here"
//@ diag: 75:45 error "no member named 'nope' in 'function::Own'"
//@ diag: 75:27 note "in instantiation of default member initializer 'Init<function::Own>::i' requested here"
//@ diag: 83:1 note "in evaluation of exception specification for 'Init<function::Own>::Init' needed here"
//@ diag: 79:24 note "expanded from macro 'CLASSES'"
//@ diag: 85:37 note "in evaluation of exception specification for 'function::I::I' needed here"
//@ diag: 86:20 note "in instantiation of function template specialization 'function::g<int>' requested here"
//@ diag: 74:53 error "no member named 'nope' in 'member::Own'"
//@ diag: 120:1 note "in instantiation of exception specification for 'Spec' requested here"
//@ diag: 78:24 note "expanded from macro 'CLASSES'"
//@ diag: 121:67 note "in evaluation of exception specification for 'member::S::S' needed here"
//@ diag: 122:18 note "in instantiation of function template specialization 'member::A<int>::f<int>' requested here"
//@ diag: 74:53 error "no member named 'nope' in 'base::Own'"
//@ diag: 125:1 note "in instantiation of exception specification for 'Spec' requested here"
//@ diag: 80:14 note "expanded from macro 'CLASSES'"
//@ diag: 126:37 note "in evaluation of exception specification for 'base::B::B' needed here"
//@ diag: 127:9 note "in instantiation of function template specialization 'base::f<int>' requested here"
template <class U> struct Spec { Spec() noexcept(U::nope); };
template <class U> struct Init { int i = U::nope; };
#define CLASSES                                                                \
  struct Own {};                                                               \
  struct S { Spec<Own> s; };                                                   \
  struct I { Init<Own> i; };                                                   \
  struct B : Spec<Own> {};

namespace function {
CLASSES
template <class T> int f() { return __is_nothrow_constructible(S); }
template <class T> int g() { return __is_nothrow_constructible(I); }
int k = f<int>() + g<int>();
}
namespace variable {
CLASSES
template <class T> constexpr bool v = __is_nothrow_constructible(S);
bool k = v<int>;
}
namespace concepts {
CLASSES
template <class T> concept C = __is_nothrow_constructible(S);
bool k = C<int>;
}
namespace clause {
CLASSES
template <class T> requires(__is_nothrow_constructible(I)) int f(T) { return 1; }
int f(...) { return 2; }
int k = f(0);
}
namespace argument {
CLASSES
template <class T, bool B = __is_nothrow_constructible(S)> int f(T) { return B; }
int k = f(0);
}
namespace initializer {
CLASSES
template <class T> struct A { bool b = __is_nothrow_constructible(S); };
A<int> a;
}
namespace lambda {
CLASSES
auto l = [](auto) { return __is_nothrow_constructible(I); };
bool k = l(0);
}
namespace member {
CLASSES
template <class T> struct A { template <class U> int f() { return __is_nothrow_constructible(S); } };
int k = A<int>().f<int>();
}
namespace base {
CLASSES
template <class T> int f() { return __is_nothrow_constructible(B); }
int k = f<int>();
}
namespace outside {
CLASSES
template <class T> int f() { return __is_nothrow_constructible(S); }
template <class T> int g() { return __is_nothrow_constructible(I); }
bool k = noexcept(S());
I i;
}
int main() {}
