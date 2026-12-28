// [basic.lookup.elab]/1, [dcl.type.elab]/2: valid twin of
// tag-beside-type-name.cpp. Functions, variables and enumerators beside a
// class are ignored, and a typedef of the class in its own scope is looked
// through, however the lookup reaches it.
//@ std: c++17
struct Z {};
typedef struct Z Z;
struct Z x;
struct ::Z y;
namespace n { struct S {}; typedef struct S S; struct S x; }
struct n::S nx;
namespace n2 { using namespace n; }
struct n2::S n2x;
namespace n3 { using n::S; struct S x; }
struct n3::S n3x;
namespace n4 { using namespace n; struct n4::S x; int f() { struct S *p = nullptr; return !p; } }

// The typedef in a reopened namespace, as an alias, twice, in an inline
// namespace, in a linkage specification and through a using-declaration.
namespace ro { struct S {}; struct T {}; struct U; }
namespace ro_before { using namespace ro; }
namespace ro {
typedef struct S S;
using T = struct T;
typedef struct U U;
typedef struct U U;
struct U { struct U *next; };
struct S x;
namespace i { struct S y; struct T z; }
}
struct ro::S rox;
struct ro_before::S rob;
struct ro_before::U rou;
namespace ro_after { using namespace ro; struct S *in; }
struct ro_after::S roa;
struct ro_after::T rot;
namespace ro_using { using ro::S; struct S x; }
struct ro_using::S rus;
namespace il { inline namespace v1 { struct S {}; } }
namespace il { inline namespace v1 { typedef struct S S; } struct S x; }
struct il::S ilx;
extern "C" { typedef struct L_ { struct L_ *next; } L; struct L_ *l1; }
extern "C" { struct M_ { int i; }; }
typedef struct M_ M_;
extern "C" { struct M_ *m1; int take(struct M_ *, struct ::M_ *); }

// A typedef of the very class, found beside it, is the same entity.
namespace m { typedef n::S S; }
int g() { using namespace n; using namespace m; struct n::S *p = nullptr; return !p; }

// The injected-class-name.
struct I { struct I *next; int f() { struct I *p = this; return !p; } };
template <class T> struct J { struct J *next; };
J<int> j;

// Friends: the class itself, a new class, and dependent ones.
namespace fr { using namespace n; typedef int D; }
class F1 { friend struct n::S; friend struct ::Z; friend class Z; friend n::S; };
namespace fr2 {
using namespace fr;
class F { friend struct D; };
struct D;
struct D *d;
}
struct FM { class X {}; };
struct FN { typedef int X; };
template <class T> class F2 { friend class T::X; friend typename T::X; };
F2<FM> f2;
template <class T> class F3 { friend typename T::X; friend T; };
F3<FN> f3;

// Names that are no types hide nothing.
struct stat { int v; };
int stat(const char *, struct stat *);
struct stat st;
int h() { struct stat s = {}; return stat("", &s); }
namespace o { extern int S; int U(int); enum { E }; }
namespace p { struct S {}; union U {}; enum E {}; }
namespace r { using namespace p; using namespace o; }
struct r::S *r1;
union r::U *r2;
enum r::E *r3;
namespace r4 { using namespace p; namespace { int S(int); } }
struct r4::S *r5;

// Declarations declare; no other namespace's typedef is in their way.
namespace t { typedef int S; typedef int D; }
namespace k {
using namespace t;
struct S;
struct S {};
struct K { friend struct D; };
}
struct k::S *k1;

// The scope's own class is found before a nominated typedef.
namespace own { using namespace t; struct S; struct S *s1; }
struct own::S *s2;

// At the instantiation of a template.
struct M { struct S {}; };
template <class T> struct Q { struct T::S *p; };
Q<M> e1;
