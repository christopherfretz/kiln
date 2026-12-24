// GNU `packed` / `aligned` on a friend declaration after the first
// instantiation of the class template: ignored with a warning, whether the
// friend's name is qualified or not. As clang 19 and 22, which warn before the
// instantiation too; g++ 13, 14 and 16.1 ignore it for that specialization,
// without a message, and apply it to the later ones.
// spec/sema-templates.md "Attributes of a specialization" (WP-5800).
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ diag: 22:51 warning "attribute declaration must precede definition"
//@ diag: 19:27 note "previous definition is here"
//@ diag: 23:51 warning "attribute declaration must precede definition"
//@ diag: 19:27 note "previous definition is here"
//@ diag: 24:51 warning "attribute declaration must precede definition"
//@ diag: 19:27 note "previous definition is here"
//@ diag: 25:51 warning "attribute declaration must precede definition"
//@ diag: 19:27 note "previous definition is here"
namespace n {
template <class T> struct S { char c; T i; };
constexpr int size = sizeof(S<int>);
struct F {
  template <class T> friend struct __attribute__((packed)) S;
  template <class T> friend struct __attribute__((packed)) n::S;
  template <class T> friend struct __attribute__((aligned(64))) S;
  template <class T> friend struct __attribute__((aligned(64))) n::S;
};
}
static_assert(sizeof(n::S<int>) == n::size);
static_assert(sizeof(n::S<short>) == 4);
