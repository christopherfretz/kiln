// WP-4543: [class.pre]/3, [dcl.enum]/4 and [basic.scope.scope]/7.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): silently discards ambiguous qualified tag definitions
//@ diag: 34:13 error "reference to 'S' is ambiguous"
//@ diag: 31:10 note "candidate found by name lookup is 'N::S'"
//@ diag: 33:31 note "candidate found by name lookup is 'N::I::S'"
//@ diag: 45:11 error "reference to 'S' is ambiguous"
//@ diag: 40:10 note "candidate found by name lookup is 'M::S'"
//@ diag: 42:31 note "candidate found by name lookup is 'M::I::S'"
//@ diag: 63:18 error "reference to 'Scoped' is ambiguous"
//@ diag: 54:14 note "candidate found by name lookup is 'Tags::Scoped'"
//@ diag: 58:16 note "candidate found by name lookup is 'Tags::I::Scoped'"
//@ diag: 64:12 error "reference to 'Opaque' is ambiguous"
//@ diag: 55:8 note "candidate found by name lookup is 'Tags::Opaque'"
//@ diag: 59:10 note "candidate found by name lookup is 'Tags::I::Opaque'"
//@ diag: 65:32 error "reference to 'Template' is ambiguous"
//@ diag: 56:28 note "candidate found by name lookup is 'Tags::Template'"
//@ diag: 60:30 note "candidate found by name lookup is 'Tags::I::Template'"
//@ diag: 66:32 error "reference to 'Template' is ambiguous"
//@ diag: 56:28 note "candidate found by name lookup is 'Tags::Template'"
//@ diag: 60:30 note "candidate found by name lookup is 'Tags::I::Template'"
//@ diag: 70:10 error "reference to 'S' is ambiguous"
//@ diag: 68:8 note "candidate found by name lookup is 'S'"
//@ diag: 69:34 note "candidate found by name lookup is 'Global::S'"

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
  enum Opaque : int;
  template<class T> struct Template;
  inline namespace I {
    enum class Scoped : int;
    enum Opaque : int;
    template<class T> struct Template;
  }
}
enum class Tags::Scoped : int { Value = UnknownValue };
enum Tags::Opaque : int;
template<class T> struct Tags::Template;
template<class T> struct Tags::Template { UnknownType body; };

struct S;
inline namespace Global { struct S; }
struct ::S { UnknownType body; };
