// [dcl.meaning.general]/2 and /3.5, [basic.scope.scope]/4: a function first
// declared in a block of an inline namespace belongs to that namespace, also
// after a friend or a definition qualified by the enclosing one. A later
// declaration of the enclosing namespace, at namespace or at block scope,
// declares another function or variable. WP-5751.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 1 2 / 3 4 5 / 6 7 / 8 9 / 10 11 / 12 13 12 / 14
extern "C" int printf(const char *, ...);
struct A {};

// A friend, then the other function: called before its definition, defined.
namespace p { inline namespace i { void f() { int h(A, int); } } }
namespace p { struct S : A { friend int p::h(A, int); }; }
namespace p { int before() { int h(A, int); return h(A(), 0); } }
namespace p { int h(A, int) { return 1; } }
int p::i::h(A, int) { return 2; }

// One that the first function would conflict with.
namespace q { inline namespace i { void f() { int h(A); int c(A); int n(A); int v(A); int e(A); } } }
namespace q {
struct S : A { friend int q::h(A); friend int q::c(A); friend int q::n(A); friend int q::v(A); friend int q::e(A); };
long block() { long h(A); return h(A()); }
long h(A) { return 3; }
constexpr int c(A) { return 4; }
static_assert(c(A()) == 4);
int n(A) noexcept { return 0; }
int v = 5;
enum E { e };
int use() { extern int v; return v; }
}

// The friend of a class template.
namespace t { inline namespace i { void f() { int h(A); } } }
namespace t { template <class T> struct S : A { friend int t::h(A); }; S<int> s; }
namespace t { int block() { int h(A); return h(A()); } }
namespace t { int h(A) { return 6; } }
int t::i::h(A) { return 7; }

// The global namespace.
inline namespace gi { void f() { int gh(A); } }
struct G : A { friend int ::gh(A); };
int gh(A) { return 8; }
int gi::gh(A) { return 9; }

// A qualified definition of a function and of a variable.
namespace d { inline namespace i { void f() { int h(int); } } }
int d::h(int) { return 10; }
namespace d { int block() { int h(int); return h(0); } }
namespace d { int h(int) { return 11; } }
namespace x { inline namespace i { void f() { extern int o; } } }
int x::o = 12;
namespace x { int block() { extern int o; return o; } }
namespace x { int o = 13; }
namespace y { inline namespace i { void f() { extern int o; } } }
int y::o = 12;

// The friend is found by argument-dependent lookup beside another function of
// the enclosing namespace.
namespace l { inline namespace i { void f() { int h(A); } } }
namespace l { struct S : A { friend int l::h(A); }; int h(A, int); }
int l::i::h(A) { return 14; }

int main() {
  printf("%d %d / %d %d %d / %d %d / %d %d / %d %d / %d %d %d / %d\n", p::before(), p::i::h(A(), 0),
         static_cast<int>(q::block()), q::c(A()), q::use(), t::block(), t::i::h(A()),
         [] { int gh(A); return gh(A()); }(), gi::gh(A()), d::i::h(0), d::block(), x::i::o, x::block(),
         y::o, h(l::S()));
}
