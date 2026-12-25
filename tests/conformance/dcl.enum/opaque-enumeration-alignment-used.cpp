// -Wenum-alignment-changed: the uses of an opaque enumeration's alignment
// that its definition can contradict: `alignof`, `alignas`, and the layout of
// a class with a member of the type (of any depth, an array, a base's). Not
// one: `sizeof` of the enumeration, a pointer to it, a variable.
//@ std: c++20
//@ skip(clang): kiln's own warning
//@ strict-diags
//@ diag: 37:34 warning "definition of 'Align' changes its alignment from 1 to 8 after that alignment, or the layout of a class with a member of the type, was used"
//@ diag: 19:6 note "previous declaration is here"
//@ diag: 38:34 warning "definition of 'Alignas' changes its alignment from 1 to 8 after that alignment, or the layout of a class with a member of the type, was used"
//@ diag: 21:6 note "previous declaration is here"
//@ diag: 39:34 warning "definition of 'Member' changes its alignment from 1 to 8 after that alignment, or the layout of a class with a member of the type, was used"
//@ diag: 23:6 note "previous declaration is here"
//@ diag: 40:35 warning "definition of 'Nested' changes its alignment from 2 to 16 after that alignment, or the layout of a class with a member of the type, was used"
//@ diag: 26:34 note "previous declaration is here"
//@ diag: 42:34 warning "definition of 'Object' changes its alignment from 1 to 8 after that alignment, or the layout of a class with a member of the type, was used"
//@ diag: 33:6 note "previous declaration is here"

enum Align : char;
constexpr int asked = alignof(Align[2]);
enum Alignas : char;
struct alignas(Alignas) Aligned { char c; };
enum Member : char;
struct Holds { char c; Member e; };
int size[sizeof(Holds)];
enum __attribute__((aligned(2))) Nested : char;
struct Base { Nested e; };
struct Mid : Base { char c; };
template <class T> struct Outer { T mid[2]; };
int deep[sizeof(Outer<Mid>)];
enum Same : char;
constexpr int same = alignof(Same);
enum Object : char;
struct Constant { char c; Object *p; Object e; };
constexpr Constant constant{'a', nullptr, Object(1)};
static_assert(constant.c == 'a' && asked == 1 && same == 1);
enum __attribute__((aligned(8))) Align : char { A };
enum __attribute__((aligned(8))) Alignas : char { B };
enum __attribute__((aligned(8))) Member : char { C };
enum __attribute__((aligned(16))) Nested : char { D };
enum Same : char { E };
enum __attribute__((aligned(8))) Object : char { F };

enum Silent : char;
constexpr Silent *pointer = nullptr;
constexpr Silent value = Silent(1);
Silent variable;
static_assert(sizeof(Silent) == 1 && sizeof(Silent[3]) == 3 && !pointer && int(value) == 1);
enum __attribute__((aligned(8))) Silent : char { G };
static_assert(alignof(Silent) == 8 && sizeof(Silent) == 1);
