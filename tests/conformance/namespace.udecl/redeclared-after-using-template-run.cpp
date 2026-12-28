// [namespace.udecl]/9 note 4, [temp.res.general]/1: calls in templates that
// find a function through a using-declaration older than the redeclaration
// that adds its default argument. A namespace's function is bound at the
// definition and called as outside of a template (`space`, `block`); GCC 13,
// 14 and 16.1 agree, clang 22 and 19 only where the function is found
// directly too (WP-5941). A class member keeps the declaration the
// using-declaration named: 2 for m(long). In `plain` to `size` the
// redeclaration precedes the template: open, GCC calls m(int, int) (WP-6484);
// clang does as kiln.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang does not see what a redeclaration adds after the using-declaration
//@ stdout: outside 5 5 5
//@ stdout: namespace 5 5 5 5 5
//@ stdout: before 2 2 2 2 2 1 2 2 2 2 2 2 2 2
//@ stdout: after 2 2 2 2 2 2
//@ stdout: instantiated before 2 5
//@ stdout: explicit specialization 5
// clang-format off
extern "C" int printf(const char *, ...);

namespace p { int f(int, int); int f(long); }
namespace q {
using p::f;
inline namespace v { int g(int, int); int g(long); }
using v::g;
}
namespace p { int f(int, int = 5); }
namespace q { inline namespace v { int g(int, int = 5); } }
template <class T> int space(T) { return q::f(0); }
template <class T> int both(T) { return q::g(0); }
template <class T> int block(T) { using q::f; return f(0); }
template <class T> int argument(T t) { return q::f(t); }
template <class T> struct Initializer { int v = q::f(0); };

struct A { int m(int, int); char m(long); int operator()(int, int); int operator()(long); };
struct DA : A { using A::m; using A::operator(); };
int A::m(int, int b = 5) { return b; }
char A::m(long) { return 2; }
int A::operator()(int, int b = 5) { return b; }
int A::operator()(long) { return 2; }
// The lookup is made at the definition only, or repeated at the
// instantiation, which rebuilds the call: both must say the same.
template <class T> int plain(T) { DA d; return d.m(0); }
template <class T> int rebuilt(T) { return DA().m(0); }
template <class T> int dependent(T t) { DA d; return d.m(t); }
template <class T> auto trailing(T) -> decltype(DA().m(0)) { DA d; return d.m(0); }
template <class T> int called(T) { DA d; return d(0); }
template <class T> int size(T) { return sizeof(DA().m(0)); }
template <class T> struct X : DA {
  int v = DA().m(0);
  int own() { return m(0); }
  int through_this() { return this->m(0); }
  friend int fr(X) { return DA().m(0); }
};
auto generic = [](auto) { DA d; return d.m(0); };
auto generic_rebuilt = [](auto) { return DA().m(0); };
int in_function() { return [](auto) { return DA().m(0); }(0); }
template <class T> int variable = DA().m(0);
template <class T> int specialized(T);
template <> int specialized(int) { DA d; return d.m(0); }

struct B { int m(int, int); int m(long); static int s(int, int); static int s(long); };
struct DB : B { using B::m; using B::s; };
// Arguments and objects that are not type-dependent, whatever they contain.
template <class U> int deleted(U) { DB d; U *p = nullptr; return d.m((delete p, 0)); }
template <class U> int thrown(U u) { DB d; return d.m(true ? 0 : throw u); }
template <class U> int literal(U u) { DB d; return d.m((int){u}); }
template <class T> int after_argument(T t) { DB d; return d.m(t); }
template <class T> int after_object(T t) { return t.m(0); }
template <class T> struct Y : DB { int g(T u) { return this->m(true ? 0 : throw u); } };
template <class T> struct U : T { using T::m; int own() { return this->m(0); } };
U<B> u;
int B::m(int, int b = 5) { return b; }
int B::m(long) { return 2; }
int B::s(int, int b = 5) { return b; }
int B::s(long) { return 2; }

int main() {
  printf("outside %d %d %d\n", DA().m(0), DB().m(0), DB::s(0));
  printf("namespace %d %d %d %d %d\n", space(0), both(0), block(0), argument(0), Initializer<int>().v);
  X<int> x;
  printf("before %d %d %d %d %d %d %d %d %d %d %d %d %d %d\n", plain(0), rebuilt(0), dependent(0),
         trailing(0), called(0), size(0), x.v, x.own(), x.through_this(), fr(x), generic(0),
         generic_rebuilt(0), in_function(), variable<int>);
  printf("after %d %d %d %d %d %d\n", deleted(0), thrown(0), literal(0), after_argument(0),
         after_object(DB()), Y<int>().g(0));
  printf("instantiated before %d %d\n", u.own(), u.m(0));
  printf("explicit specialization %d\n", specialized(0));
}
namespace p { int f(int, int b) { return b; } int f(long) { return 2; } }
namespace q { inline namespace v { int g(int, int b) { return b; } int g(long) { return 2; } } }
