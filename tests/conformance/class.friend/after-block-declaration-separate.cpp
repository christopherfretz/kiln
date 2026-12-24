// [basic.link]/6, [dcl.meaning.general]/3.5: a block-scope function
// declaration belongs to the innermost enclosing namespace. A friend whose
// target scope is another namespace, or an inline namespace of it, declares
// another function, and so does one after an uninstantiated template's block
// declaration ([temp.spec.general]/2): none of these conflicts on the return
// type. Friends of the same function are redeclarations. WP-5751.
//@ std: c++20
//@ strict-diags
namespace a { void f() { int h(int); } }
namespace b { struct S { friend long h(int); }; }
namespace a { namespace n { struct S { friend long h(int); }; } }
struct Sg { friend long h(int); };

namespace c { inline namespace i { void f() { int h(int); } } struct S { friend long h(int); }; }
namespace d { void f() { int h(int); } inline namespace i { struct S { friend long h(int); }; } }

namespace e { namespace { void f() { int h(int); } } struct S { friend long h(int); }; }
namespace g { template <class T> void f() { int h(int); } struct S { friend long h(int); }; }
namespace j { struct M { int h(int); void f() { int h(long); } }; struct S { friend char h(int); }; }
namespace k { void f() { int h(int); } struct S { template <class T> friend long h(T); }; }

// The same function: valid redeclarations in every form.
namespace p {
struct A {};
void f() { int h(A); int o(A); void n(A) noexcept; }
void f2() { int h(A); }
struct S { friend int h(A); friend int o(A) { return 1; } friend void n(A) noexcept(true); };
template <class T> struct R { friend int h(A); };
R<int> r1;
R<long> r2;
struct Q { friend int p::h(A); friend int p::o(A); };
int h(A) { return 2; }
}
struct Q { friend int p::h(p::A); };

// A qualified friend finds a block-scope declaration.
namespace q { void f() { int h(int); int w(long); } inline namespace i { void f2() { int v(int); } } }
struct T { friend int q::h(int); friend int q::v(int); };
template <class X> struct U { friend int q::w(X); friend int q::h(int); };
U<long> u;

// So does a qualified definition.
namespace x { void f() { int h(int); extern int v; } inline namespace i { void f2() { int k(int); } } }
int x::h(int) { return 1; }
int x::v = 1;
int x::k(int) { return h(1) + v; }

// C language linkage makes one function of two namespaces' declarations.
namespace l1 { extern "C" { void l1_f() { int l_h(int); } } }
namespace l2 { extern "C" { struct S { friend int l_h(int); }; } }

// A variable of the same name in a class is another entity.
void vf() { extern int v; }
struct V { static long v; };
long V::v = 1;
