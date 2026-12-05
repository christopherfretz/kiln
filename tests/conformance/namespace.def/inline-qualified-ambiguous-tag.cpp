// WP-4543: [class.pre]/3, [dcl.enum]/4 and [basic.scope.scope]/7.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): silently discards ambiguous qualified tag definitions
//@ diag: 28:13 error "reference to 'S' is ambiguous"
//@ diag: 25:10 note "candidate found by name lookup is 'N::S'"
//@ diag: 27:31 note "candidate found by name lookup is 'N::I::S'"
//@ diag: 39:11 error "reference to 'S' is ambiguous"
//@ diag: 34:10 note "candidate found by name lookup is 'M::S'"
//@ diag: 36:31 note "candidate found by name lookup is 'M::I::S'"
//@ diag: 55:18 error "reference to 'Scoped' is ambiguous"
//@ diag: 48:14 note "candidate found by name lookup is 'Tags::Scoped'"
//@ diag: 51:16 note "candidate found by name lookup is 'Tags::I::Scoped'"
//@ diag: 56:32 error "reference to 'Template' is ambiguous"
//@ diag: 49:28 note "candidate found by name lookup is 'Tags::Template'"
//@ diag: 52:30 note "candidate found by name lookup is 'Tags::I::Template'"
//@ diag: 60:10 error "reference to 'S' is ambiguous"
//@ diag: 58:8 note "candidate found by name lookup is 'S'"
//@ diag: 59:34 note "candidate found by name lookup is 'Global::S'"

template<class T> concept Complete = requires { sizeof(T); };

namespace N {
  struct S { int a; };
  using Original = S;
  inline namespace I { struct S; }
  struct N::S { int b; };
  static_assert(!Complete<I::S>);
  static_assert(requires(Original v) { v.a; });
}

namespace M {
  struct S;
  using Original = S;
  inline namespace I { struct S; }
}
// Neither earlier tag is defined and the discarded body is not checked.
struct M::S { UnknownType body; };
static_assert(!Complete<M::Original>);
static_assert(!Complete<M::I::S>);

namespace A { inline namespace I { struct S; } }
struct A::S { int value; };
static_assert(requires(A::I::S v) { v.value; });

namespace Tags {
  enum class Scoped : int;
  template<class T> struct Template;
  inline namespace I {
    enum class Scoped : int;
    template<class T> struct Template;
  }
}
enum class Tags::Scoped : int { Value = UnknownValue };
template<class T> struct Tags::Template { UnknownType body; };

struct S;
inline namespace Global { struct S; }
struct ::S { UnknownType body; };
