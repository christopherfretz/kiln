// [basic.lookup.elab]/1, [dcl.type.elab]/2: a typedef-name in the way of a
// tag that it does not designate: one of a cv-qualified type, of a class of
// another name, of the class of another nominated namespace, and one that a
// nearer namespace-name does not hide.
// Valid twin: tag-beside-type-name-one-type.cpp.
//@ std: c++17
//@ expect: compile-fail
//@ strict-diags
//@ diag: 44:12 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 39:22 note "type declaration hidden"
//@ diag: 42:29 note "declaration hides type"
//@ diag: 49:12 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 39:22 note "type declaration hidden"
//@ diag: 47:39 note "declaration hides type"
//@ diag: 53:62 error "reference to 'S' is ambiguous"
//@ diag: 39:22 note "candidate found by name lookup is 'a::S'"
//@ diag: 52:35 note "candidate found by name lookup is 'b3::S'"
//@ diag: 58:12 error "reference to 'S' is ambiguous"
//@ diag: 56:23 note "candidate found by name lookup is 'b4::S'"
//@ diag: 56:63 note "candidate found by name lookup is 'b4::i::S'"
//@ diag: 60:12 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 39:22 note "type declaration hidden"
//@ diag: 56:23 note "type declaration hidden"
//@ diag: 56:63 note "declaration hides type"
//@ diag: 66:12 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 63:23 note "type declaration hidden"
//@ diag: 39:22 note "type declaration hidden"
//@ diag: 64:28 note "declaration hides type"
//@ diag: 70:38 error "typedef 'N' cannot be referenced with the 'struct' specifier"
//@ diag: 69:13 note "declared here"
//@ diag: 71:58 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 64:28 note "declared here"
//@ diag: 75:50 error "typedef 'S8' cannot be referenced with the 'struct' specifier"
//@ diag: 75:39 note "declared here"
//@ diag: 75:82 error "typedef 'S8' cannot be referenced with the 'struct' specifier"
//@ diag: 75:39 note "declared here"
//@ diag: 76:46 error "typedef 'S8' cannot be referenced with the 'struct' specifier"
//@ diag: 76:35 note "declared here"
namespace a { struct S { int v; }; struct T {}; }

// The class alone in one nominated namespace, a typedef of it in another.
namespace b1 { typedef a::S S; }
namespace c1 { using namespace a; using namespace b1; }
struct c1::S *p1;

// A typedef `S` of the class `T`, beside another class `S`.
namespace n2 { struct T {}; typedef T S; }
namespace c2 { using namespace a; using namespace n2; }
struct c2::S *p2;

// `const a::S` is another type.
namespace b3 { typedef const a::S S; }
namespace d3 { using namespace a; using namespace b3; struct S *p3; }

// One nominated namespace with a class beside a typedef of another type.
namespace b4 { struct S {}; inline namespace i { typedef a::S S; } }
namespace c4 { using namespace b4; }
struct c4::S *p4;
namespace d4 { using namespace b4; using namespace a; }
struct d4::S *q4;

// Two classes and a typedef-name: the typedef-name decides the text.
namespace n5 { struct S {}; }
namespace t5 { typedef int S; }
namespace c5 { using namespace a; using namespace n5; using namespace t5; }
struct c5::S *p5;

// A namespace-name is no type and hides nothing.
typedef int N;
namespace n6 { namespace N {} struct N *p6; }
namespace n7 { using namespace t5; namespace S {} struct S *p7; }

// A typedef `S` of the scope's own class `T`, before a farther class `S`.
struct S8 {};
namespace n8 { struct T {}; typedef T S8; struct S8 *p8; class K { friend struct S8; }; }
int f8() { struct T {}; typedef T S8; struct S8 *p = nullptr; return !p; }
