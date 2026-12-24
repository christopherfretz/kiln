// GNU `packed` / `aligned` on a friend declaration after a specialization of
// the class template was instantiated: that one stays as it is, which is
// reported, whether the friend's name is qualified or not. clang 19 and 22 warn
// at the same places, and before an instantiation too; g++ 13, 14 and 16.1
// leave the specialization as it is without a message. Later specializations:
// Inputs/template-redecl-friends-gxx.h. spec/sema-templates.md "Attributes of a
// specialization" (WP-5800, WP-6197).
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ diag: 26:51 warning "attribute declaration must precede definition"
//@ diag: 20:27 note "previous definition is here"
//@ diag: 27:51 warning "attribute declaration must precede definition"
//@ diag: 21:27 note "previous definition is here"
//@ diag: 28:51 warning "attribute declaration must precede definition"
//@ diag: 22:27 note "previous definition is here"
//@ diag: 29:51 warning "attribute declaration must precede definition"
//@ diag: 23:27 note "previous definition is here"
namespace n {
template <class T> struct P { char c; T i; };
template <class T> struct Q { char c; T i; };
template <class T> struct A { char c; T i; };
template <class T> struct B { char c; T i; };
constexpr int size = sizeof(P<int>), sizes = sizeof(Q<int>) + sizeof(A<int>) + sizeof(B<int>);
struct F {
  template <class T> friend struct __attribute__((packed)) P;
  template <class T> friend struct __attribute__((packed)) n::Q;
  template <class T> friend struct __attribute__((aligned(64))) A;
  template <class T> friend struct __attribute__((aligned(64))) n::B;
};
}
static_assert(n::size == 8 && n::sizes == 24);
static_assert(sizeof(n::P<int>) == 8 && sizeof(n::Q<int>) == 8);
static_assert(sizeof(n::A<int>) == 8 && sizeof(n::B<int>) == 8);
