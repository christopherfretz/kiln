// [temp.deduct.general]/7, [temp.inst]/3, spec/ast.md §5.8 "Position"
// (WP-6073): as use-array-new-unread-member-refused.cpp, in the constant of
// a template argument, in a requirement and in a default template argument.
// It is refused whether or not it reads an element that is left out.
// GCC 16.1 answers false and takes the other function where it does, and
// answers true and takes the template where it does not
// (docs/status/deviations.md).
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang crashes here
//@ diag: 22:47 error "no matching constructor for initialization of 'Unread'"
//@ diag: 22:47 error "no matching constructor for initialization of 'Read'"
//@ diag: 22:47 error "no matching constructor for initialization of 'UnreadArgument'"
//@ diag: 22:47 error "no matching constructor for initialization of 'ReadArgument'"
constexpr int line(int l = __builtin_LINE()) { return l; }
struct Unread { int v; constexpr Unread(int a) : v(a) {} };
struct Read { int v; constexpr Read(int a) : v(a) {} };
struct UnreadArgument { int v; constexpr UnreadArgument(int a) : v(a) {} };
struct ReadArgument { int v; constexpr ReadArgument(int a) : v(a) {} };
template <int I> struct Value {};
template <class E> struct Member {
  E *p = new E[line() < 1000 ? 2 : 4]{{1}, {2}};
  constexpr int get(int i) { int r = p[i].v; delete[] p; return r; }
};
#line 1500
template <class T> bool unread() { return requires { typename Value<Member<T>{}.get(1)>; }; }
template <class T> bool read() { return requires { typename Value<Member<T>{}.get(3)>; }; }
bool a = unread<Unread>();
bool b = read<Read>();
template <class T, class = Value<Member<T>{}.get(1)>> int unread_argument(T *) { return 1; }
int unread_argument(...);
template <class T, class = Value<Member<T>{}.get(3)>> int read_argument(T *) { return 1; }
int read_argument(...);
int c = unread_argument((UnreadArgument *)nullptr);
int d = read_argument((ReadArgument *)nullptr);
