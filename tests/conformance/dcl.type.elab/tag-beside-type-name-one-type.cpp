// [basic.lookup.elab]/1, [dcl.typedef]/3: a typedef-name found beside the
// very class or enumeration it designates is one result with it, the tag, in
// one scope or in one nominated namespace. The C library headers have the
// shape: `using ::tm;` beside `typedef struct ::tm tm;`.
// Ill-formed twin: tag-beside-type-name-one-type-bad.cpp.
//@ std: c++17
namespace a { struct S { int v; }; union U { int v; }; enum E { e0 }; }

// One nominated namespace has both, also in its inline namespace.
namespace b {
using a::S; typedef a::S S;
using U = a::U; using a::U;
using a::E; inline namespace i { typedef enum a::E E; }
}
namespace c { using namespace b; }
extern struct c::S *c1;
extern union c::U *c2;
extern enum c::E *c3;
static_assert(__is_same(decltype(c1), a::S *));
static_assert(__is_same(decltype(c2), a::U *));
static_assert(__is_same(decltype(c3), a::E *));
extern struct b::S *c4;
extern enum b::E *c5;

// Two nominated namespaces, each with both.
namespace b2 { typedef a::S S; using a::S; }
namespace c2n { using namespace b; using namespace b2; }
extern struct c2n::S *d1;

// The C library's shape.
extern "C" { struct tm { int tm_sec; }; }
namespace lib { using ::tm; }
namespace lib { inline namespace v1 { typedef struct ::tm tm; } }
namespace user { using namespace lib; }
extern struct user::tm *tm1;
extern struct lib::tm *tm2;
extern struct tm *tm3;
static_assert(__is_same(decltype(tm1), ::tm *) && __is_same(decltype(tm2), ::tm *));

// An alias of the class through an alias template.
template <class T> using Id = T;
namespace b3 { using a::S; using S = Id<a::S>; }
namespace c4n { using namespace b3; }
extern struct c4n::S *e1;

// Unqualified names, with the typedef at the directive's own
// scope, in an inline and in an unnamed namespace.
namespace g { struct G {}; struct H {}; struct I {}; struct J {}; }
using namespace g;
typedef g::G G;
inline namespace gi { using H = g::H; }
namespace { typedef g::I I; }
namespace gn { using namespace g; typedef g::J J; }
using namespace gn;
struct G *g1;
struct H *g2;
struct I *g3;
struct J *g4;

// A friend declaration finds the class.
namespace f {
using a::S; typedef a::S S;
class K { friend struct S; static int k; };
}
int a_f(struct f::S *) { return 0; }

// A block with both, and one with a typedef of the block's own class.
int bl() {
  using a::S;
  typedef a::S S;
  struct S *p = nullptr;
  union V {};
  typedef union V V;
  typedef V V;
  union V *q = nullptr;
  { using namespace a; using S = a::S; union U *r = nullptr; return !p + !q + !r; }
}
