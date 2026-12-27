// A candidate set that lacks what [basic.lookup.argdep] or another compiler
// finds says so (spec/ast.md §18.13.11, WP-5763): `incomplete:depth` and
// `incomplete:unsearched`, one line per cause, kept through a precompiled
// header and a module image.
//@ std: c++20
//@ written-refs: call-candidates-not-searched.refs
int touch(...);
int touch(void (*)(int), int);
namespace o { int touch(const int &, ...); }
namespace acme {
struct E {};
template <class T> struct Box {};
int touch(E, int);
struct S { void m(int); void m(long); };
struct F { friend int o::touch(const int &, ...); };
template <class T> using Alias = decltype([] {});
auto before(decltype([] {}) f, auto) { return f; }
} // namespace acme
template <class T> struct W {};
template <int N> struct Nest { using type = W<typename Nest<N - 1>::type>; };
template <> struct Nest<0> { using type = acme::E; };
void od(int);
template <class T> void od(acme::Box<T>);

// The walk over the argument's type ends at 32 nested template arguments.
int whole = touch(Nest<32>::type{}, 1);
int depth = touch(Nest<33>::type{}, 1);
// A class template named by a function template of an overload set: g++.
int overload_set = touch(od, 1);
// The class of the member functions of an overload set: g++.
int touch(void (acme::S::*)(int), int);
int member_set = touch(&acme::S::m, 1);
// A friend declared into another namespace: /4.2 and g++ 16.
int friend_elsewhere = touch(acme::F{});
// The lambda of an alias template: g++.
int alias_closure = touch(acme::Alias<int>{});
// The lambda in a parameter before an `auto` one: g++ and clang; kiln
// searches no namespace for it and selects the global function (WP-6086).
int parameter_closure = touch(acme::before({}, 1));
// The same in an instantiation.
template <class T> int in_template(T t) { return touch(t) + touch(od, sizeof(t)); }
int instantiated = in_template(acme::F{}) + in_template(1);
