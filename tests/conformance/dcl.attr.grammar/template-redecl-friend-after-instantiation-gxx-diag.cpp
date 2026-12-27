// GNU `packed` / `aligned` on a friend declaration after the class's
// definition: a warning only where a class instantiated before goes without the
// attribute, or where it gives nothing at all. clang 19 and 22 drop it always,
// and g++ 13, 14 and 16.1 say nothing. spec/sema-templates.md "Attributes of a
// specialization" (WP-6197).
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang 19 and 22 drop the attribute without an instantiation too
//@ diag: 44:36 warning "attribute declaration must precede definition"
//@ diag: 26:31 note "expanded from macro 'PACKED'"
//@ diag: 41:27 note "previous definition is here"
//@ diag: 44:43 warning "attribute declaration must precede definition"
//@ diag: 27:35 note "expanded from macro 'ALIGNED'"
//@ diag: 41:27 note "previous definition is here"
//@ diag: 48:46 warning "attribute 'aligned' is already applied with different arguments"
//@ diag: 27:35 note "expanded from macro 'ALIGNED'"
//@ diag: 44:43 note "previous attribute is here"
//@ diag: 27:35 note "expanded from macro 'ALIGNED'"
//@ diag: 58:46 warning "attribute declaration must precede definition"
//@ diag: 27:35 note "expanded from macro 'ALIGNED'"
//@ diag: 57:50 note "previous definition is here"
//@ diag: 70:55 warning "attribute declaration must precede definition"
//@ diag: 26:31 note "expanded from macro 'PACKED'"
//@ diag: 63:10 note "previous definition is here"
#define PACKED __attribute__((packed))
#define ALIGNED(n) __attribute__((aligned(n)))
// Nothing is instantiated from the template: a name, a partial and an explicit
// specialization.
template <class T> struct Unused { char c; T i; };
extern Unused<int> *named;
template <class T> struct Unused<T *> { char c; int i; };
template <> struct Unused<char> { char c; int i; };
constexpr int unused = sizeof(Unused<char *>) + sizeof(Unused<char>);
struct F1 { template <class T> friend struct PACKED Unused; };
// Every specialization is `packed` already.
template <class T> struct PACKED Packed { char c; T i; };
constexpr int packed = sizeof(Packed<int>);
struct F2 { template <class T> friend struct PACKED ::Packed; };
// Each attribute once, for any number of specializations.
template <class T> struct Two { char c; T i; };
constexpr int two = sizeof(Two<int>) + sizeof(Two<long>);
struct F3 {
  template <class T> friend struct PACKED ALIGNED(64) Two; // two warnings
};
// The same again is not dropped: later specializations have it.
struct F4 { template <class T> friend struct PACKED ALIGNED(64) Two; };
struct F5 { template <class T> friend struct ALIGNED(128) Two; }; // another value
static_assert(sizeof(Two<int>) == 8 && sizeof(Two<short>) == 64);
// An `aligned` of an earlier declaration that the definition does not repeat.
template <class T> struct ALIGNED(64) Repeated;
template <class T> struct ALIGNED(16) Repeated;
struct F6 { template <class T> friend struct ALIGNED(64) Repeated; };
template <class T> struct Repeated { char c; T i; };
static_assert(sizeof(Repeated<int>) == 64);
// Beside a dependent `aligned` the friend's gives nothing at all.
template <class T> struct ALIGNED(sizeof(T) * 8) Dependent { char c; T i; };
struct F7 { template <class T> friend struct ALIGNED(64) ::Dependent; }; // warning
static_assert(sizeof(Dependent<int>) == 32);
// A member class: not with the enclosing class, but when it is instantiated.
template <class U> struct Outer {
  struct M { char c; U i; };
  struct N { char c; U i; };
  struct G;
  struct H;
};
Outer<int> outer;
constexpr int member = sizeof(Outer<long>::N);
template <class U> struct Outer<U>::G { friend struct PACKED M; };
template <class U> struct Outer<U>::H { friend struct PACKED N; }; // warning
static_assert(sizeof(Outer<int>::M) == 5 && sizeof(Outer<int>::N) == 5);
static_assert(sizeof(Outer<long>::M) == 9 && sizeof(Outer<long>::N) == 16);
// A member class of a partial specialization, with the primary template's
// instantiated, and an explicitly specialized one.
template <class U> struct Partial { struct M { char c; U i; }; };
template <class U> struct Partial<U *> { struct M { char c; U i; }; struct G; };
constexpr int primary = sizeof(Partial<int>::M);
template <> struct Partial<char *>::M { char c; int i; };
constexpr int special = sizeof(Partial<char *>::M);
template <class U> struct Partial<U *>::G { friend struct PACKED M; };
static_assert(sizeof(Partial<int *>::M) == 5);
// The strictest `aligned` counts, also when it is not the first: no warning.
template <class T> struct ALIGNED(16) Stricter;
template <class T> struct ALIGNED(64) Stricter;
struct F8 { template <class T> friend struct ALIGNED(64) Stricter; };
template <class T> struct Stricter { char c; T i; };
static_assert(sizeof(Stricter<int>) == 64);
