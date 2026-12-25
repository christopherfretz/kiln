// [temp.deduct.general]/7, [temp.inst]/3, spec/ast.md §5.8 "Position"
// (WP-6073): the use of a default member initializer in a substitution
// leaves out elements that have no initializer. The error is in the
// instantiation of that initializer, outside the immediate context, so it
// is no substitution failure, as in clang. GCC 16.1 accepts all of these
// (docs/status/deviations.md).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 21:31 error "no matching constructor for initialization of 'Concept'"
//@ diag: 21:31 error "no matching constructor for initialization of 'Body'"
//@ diag: 21:31 error "no matching constructor for initialization of 'Result'"
constexpr int line(int l = __builtin_LINE()) { return l; }
struct Concept { int v; constexpr Concept(int a) : v(a) {} };
struct Body { int v; constexpr Body(int a) : v(a) {} };
struct Result { int v; constexpr Result(int a) : v(a) {} };
struct Fits { int v; constexpr Fits(int a) : v(a) {} };
#define BOUND line() < 1000 ? 2 : 4
#define FIRST { int r = p[0].v; delete[] p; return r; }
// At a use before line 1000 the list is full.
template <class E> struct Member {
  E *p = new E[BOUND]{{1}, {2}};
  constexpr int get() FIRST
};
template <class T> concept Full = requires { Member<T>{}.get(); };
static_assert(Full<Fits>);
#line 1500
template <class T> concept Usable = requires { Member<T>{}.get(); };
bool a = Usable<Concept>;
template <class T> bool body() { return requires { Member<T>{}.get(); }; }
bool b = body<Body>();
template <class T> auto result(T *) -> decltype(Member<T>{}.get()) { return 1; }
int result(...);
int c = result((Result *)nullptr);
