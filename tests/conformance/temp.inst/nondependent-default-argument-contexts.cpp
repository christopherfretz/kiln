// [dcl.fct.default]/5, [temp.inst]/5 (WP-3984).
// Namespace contexts require definitions named by the omitted argument.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++23
//@ diag: 32:44 error "static assertion failed"
//@ diag: 33:15 note "in instantiation of function template specialization 'Alias::g<int>' requested here"
//@ diag: 37:44 error "static assertion failed"
//@ diag: 38:15 note "in instantiation of function template specialization 'Requirement::g<int>' requested here"
//@ diag: 42:44 error "static assertion failed"
//@ diag: 43:15 note "in instantiation of function template specialization 'FreeFunction::g<int>' requested here"
//@ diag: 47:44 error "static assertion failed"
//@ diag: 48:15 note "in instantiation of function template specialization 'OrdinaryClass::g<int>' requested here"
//@ diag: 52:44 error "static assertion failed"
//@ diag: 53:15 note "in instantiation of function template specialization 'Variable::g<int>' requested here"
//@ diag: 57:44 error "static assertion failed"
//@ diag: 58:15 note "in instantiation of function template specialization 'GenericLambda::g<int>' requested here"
//@ diag: 62:44 error "static assertion failed"
//@ diag: 63:15 note "in instantiation of function template specialization 'Sizeof::g<int>' requested here"
//@ diag: 65:9 note "in instantiation of function template specialization 'Sizeof::h<int>' requested here"
//@ diag: 68:44 error "static assertion failed"
//@ diag: 69:15 note "in instantiation of function template specialization 'Noexcept::g<int>' requested here"
//@ diag: 71:10 note "in instantiation of function template specialization 'Noexcept::h<int>' requested here"
//@ diag: 74:44 error "static assertion failed"
//@ diag: 75:15 note "in instantiation of function template specialization 'NestedSizeof::g<int>' requested here"
//@ diag: 77:9 note "in instantiation of function template specialization 'NestedSizeof::h<int>' requested here"
//@ diag: 80:44 error "static assertion failed"
//@ diag: 81:15 note "in instantiation of function template specialization 'Typeid::g<int>' requested here"
//@ diag: 83:11 note "in instantiation of function template specialization 'Typeid::h<int>' requested here"
namespace std { class type_info; }
namespace Alias {
template<class T> int g(T) { static_assert(false); return 1; }
int f(int x = g(0)) { return x; }
template<class T> using Type = decltype(f());
}
namespace Requirement {
template<class T> int g(T) { static_assert(false); return 1; }
int f(int x = g(0)) { return x; }
template<class T> concept C = requires { f(); };
}
namespace FreeFunction {
template<class T> int g(T) { static_assert(false); return 1; }
int f(int x = g(0)) { return x; }
template<class T> int h(T, int x = f());
}
namespace OrdinaryClass {
template<class T> int g(T) { static_assert(false); return 1; }
int f(int x = g(0)) { return x; }
struct S { template<class T> int h(T, int x = f()); };
}
namespace Variable {
template<class T> int g(T) { static_assert(false); return 1; }
int f(int x = g(0)) { return x; }
template<class T> int v = f();
}
namespace GenericLambda {
template<class T> int g(T) { static_assert(false); return 1; }
int f(int x = g(0)) { return x; }
auto l = []<class T>(T, int x = f()) { return x; };
}
namespace Sizeof {
template<class T> int g(T) { static_assert(false); return 1; }
int f(int x = g(0)) { return x; }
template<class T> int h(T) { return sizeof(f()); }
int v = h(1);
}
namespace Noexcept {
template<class T> int g(T) { static_assert(false); return 1; }
int f(int x = g(0)) { return x; }
template<class T> bool h(T) { return noexcept(f()); }
bool v = h(1);
}
namespace NestedSizeof {
template<class T> int g(T) { static_assert(false); return 1; }
int f(int x = g(0)) { return x; }
template<class T> int h(T) { return sizeof(T() + f()); }
int v = h(1);
}
namespace Typeid {
template<class T> int g(T) { static_assert(false); return 1; }
int f(int x = g(0)) { return x; }
template<class T> const std::type_info &h(T) { return typeid(f()); }
auto &v = h(1);
}
