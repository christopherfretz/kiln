// [expr.prim.req.nested]/1, [temp.constr.op]/2, /3: a skipped operand of a
// nested requirement instantiates nothing. `Inj<X>` would define the friend
// `probe` finds, and the program would print 50 (WP-5771).
//@ expect: run
//@ std: c++20
//@ stdout: 7 7 50
extern "C" int printf(const char *, ...);
struct X {};
struct Y { using a = int; };
template <class T> struct Tag { friend constexpr auto probe(Tag); };
template <class T> struct Inj { friend constexpr auto probe(Tag<T>) { return 1; } };
template <class T> concept Has = requires { probe(Tag<T>{}); };
template <class T> concept A = requires { typename T::a; };
template <class T> concept C = requires { requires A<T> && (sizeof(Inj<T>) > 0); };
template <class T> concept D = requires { requires !A<T*> || (sizeof(Inj<T*>) > 0); };
constexpr bool c = C<X>;
constexpr bool d = D<X>;
constexpr bool e = C<Y>;
static_assert(!c && d && e);
int main() { printf("%d %d %d\n", Has<X> ? 50 : 7, Has<X *> ? 50 : 7, Has<Y> ? 50 : 7); }
