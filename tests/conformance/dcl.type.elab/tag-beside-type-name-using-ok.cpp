// [namespace.udecl]/1: a using-declaration names a typedef-name for a class
// when its lookup finds both. An elaborated-type-specifier still finds the
// class through another using-declaration of the scope, and looks through a
// typedef-name declared in the class's own scope.
// Ill-formed twin: tag-beside-type-name-using.cpp.
//@ std: c++17
namespace N { struct S {}; enum E { e0 }; }
namespace M { typedef N::S S; }
namespace a { using N::S; typedef N::S S; }
namespace o { struct S {}; typedef struct S S; enum E { e1 }; typedef enum E E; }

// Each using-declaration names one of the two, or one names the class.
int f1() { using N::S; using M::S; struct S *p = 0; return !p; }
int f2() { using M::S; using N::S; struct S *p = 0; return !p; }
int f3() { using N::S; using a::S; struct S *p = 0; return !p; }
int f4() { using a::S; using N::S; struct S *p = 0; return !p; }
int f5() { using N::S; typedef N::S S; struct S *p = 0; return !p; }

// Both from one place.
int g1() { using o::S; struct S *p = 0; return !p; }
int g2() { using o::E; enum E *p = 0; return !p; }
namespace ao { using o::S; typedef o::S S; }
int g3() { using ao::S; struct S *p = 0; return !p; }

// A friend finds the class in the namespace the same way.
namespace d1 { using N::S; using a::S; class K { friend struct S; static int k; }; }
namespace d2 { using a::S; using N::S; class K { friend struct S; static int k; }; }
namespace d3 { using o::S; class K { friend struct S; static int k; }; }
namespace d4 { using N::S; using M::S; class K { friend struct S; static int k; }; }

// A nominated namespace: `struct S` finds the class itself.
int h1() { using namespace a; struct S *p = 0; return !p; }
extern struct a::S *h2;
static_assert(__is_same(decltype(h2), N::S *));
