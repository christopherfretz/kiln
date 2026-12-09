// [dcl.attr.deprecated]/4, [enum.udecl] (WP-4855): a using-enum-declaration
// naming a deprecated enumeration (or an alias to one, or a deprecated alias)
// warns at namespace, class, and block scope, and in a class template
// definition (once, not again on instantiation), unless in a deprecated
// context.
//@ expect: compile-ok
//@ strict-diags
//@ args: -std=c++23
//@ diag: 47:16 warning "'E' is deprecated: dep E"
//@ diag: 45:14 note "'E' has been explicitly marked deprecated here"
//@ diag: 58:14 warning "'E' is deprecated: dep E"
//@ diag: 45:14 note "'E' has been explicitly marked deprecated here"
//@ diag: 59:18 warning "'NE' is deprecated: dep NE"
//@ diag: 51:16 note "'NE' has been explicitly marked deprecated here"
//@ diag: 60:22 warning "'HE' is deprecated: dep HE"
//@ diag: 54:16 note "'HE' has been explicitly marked deprecated here"
//@ diag: 61:14 warning "'EAlias' is deprecated: dep E"
//@ diag: 45:14 note "'E' has been explicitly marked deprecated here"
//@ diag: 62:14 warning "'DepAlias' is deprecated: dep alias"
//@ diag: 48:18 note "'DepAlias' has been explicitly marked deprecated here"
//@ diag: 66:14 warning "'E' is deprecated: dep E"
//@ diag: 45:14 note "'E' has been explicitly marked deprecated here"
//@ diag: 67:18 warning "'NE' is deprecated: dep NE"
//@ diag: 51:16 note "'NE' has been explicitly marked deprecated here"
//@ diag: 68:22 warning "'HE' is deprecated: dep HE"
//@ diag: 54:16 note "'HE' has been explicitly marked deprecated here"
//@ diag: 69:14 warning "'DepAlias' is deprecated: dep alias"
//@ diag: 48:18 note "'DepAlias' has been explicitly marked deprecated here"
//@ diag: 73:14 warning "'EAlias' is deprecated: dep E"
//@ diag: 45:14 note "'E' has been explicitly marked deprecated here"
//@ diag: 77:14 warning "'E' is deprecated: dep E"
//@ diag: 45:14 note "'E' has been explicitly marked deprecated here"
//@ diag: 78:18 warning "'NE' is deprecated: dep NE"
//@ diag: 51:16 note "'NE' has been explicitly marked deprecated here"
//@ diag: 79:22 warning "'HE' is deprecated: dep HE"
//@ diag: 54:16 note "'HE' has been explicitly marked deprecated here"
//@ diag: 80:14 warning "'EAlias' is deprecated: dep E"
//@ diag: 45:14 note "'E' has been explicitly marked deprecated here"
//@ diag: 81:14 warning "'DepAlias' is deprecated: dep alias"
//@ diag: 48:18 note "'DepAlias' has been explicitly marked deprecated here"
//@ diag: 98:14 warning "'E' is deprecated: dep E"
//@ diag: 45:14 note "'E' has been explicitly marked deprecated here"
//@ diag: 101:14 warning "'E' is deprecated: dep E"
//@ diag: 45:14 note "'E' has been explicitly marked deprecated here"
enum class [[deprecated("dep E")]] E { a, b };
enum class Ok { c, d };
using EAlias = E;
using DepAlias [[deprecated("dep alias")]] = Ok;

namespace NS {
  enum class [[deprecated("dep NE")]] NE { x };
}
struct Holder {
  enum class [[deprecated("dep HE")]] HE { y };
};

namespace N1 {
  using enum E;
  using enum NS::NE;
  using enum Holder::HE;
  using enum EAlias;
  using enum DepAlias;
}

struct C1 {
  using enum E;
  using enum NS::NE;
  using enum Holder::HE;
  using enum DepAlias;
};

struct C2 {
  using enum EAlias;
};

void block_scope() {
  using enum E;
  using enum NS::NE;
  using enum Holder::HE;
  using enum EAlias;
  using enum DepAlias;
}

namespace [[deprecated]] DepNS {
  using enum E;
}
struct [[deprecated]] DepC {
  using enum E;
};
[[deprecated]] void dep_fn() {
  using enum E;
}
template<class T> struct [[deprecated]] DepTC {
  using enum E;
};

template<class T> struct TC1 {
  using enum E;
};
template<class T> struct TC2 {
  using enum E;
};
TC2<int> tc2;
