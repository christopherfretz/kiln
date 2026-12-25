// -Wenum-alignment-changed: a constant expression that only names a class
// behind a pointer or reference does not use its layout, whether the class was
// complete then or later; one that makes or reads an object of the class does,
// also after the first.
//@ std: c++20
//@ skip(clang): kiln's own warning
//@ strict-diags
//@ diag: 39:34 warning "definition of 'Used' changes its alignment from 1 to 8 after that alignment, or the layout of a class with a member of the type, was used"
//@ diag: 29:6 note "previous declaration is here"
//@ diag: 40:34 warning "definition of 'InArray' changes its alignment from 1 to 8 after that alignment, or the layout of a class with a member of the type, was used"
//@ diag: 33:6 note "previous declaration is here"
//@ diag: 56:34 warning "definition of 'Unread' changes its alignment from 1 to 8 after that alignment, or the layout of a class with a member of the type, was used"
//@ diag: 52:6 note "previous declaration is here"

enum Silent : char;
struct Holds { char c; Silent e; };
constexpr const Holds *null = nullptr;
constexpr Holds (*rows)[3] = nullptr;
struct Later;
constexpr Later *later = nullptr;
struct Later { char c; Silent e; Holds h; };
struct Points { const Holds *p; const Later &(*f)(Later &); int n; };
constexpr Points points{nullptr, nullptr, 3};
constexpr bool test(const Holds *p, int n) { return !p && n == 3; }
static_assert(test(null, points.n) && !rows && !later && !points.p);
template <const Holds *P> struct Argument { static constexpr bool value = P == nullptr; };
static_assert(Argument<nullptr>::value);
enum __attribute__((aligned(8))) Silent : char { S };
enum Used : char;
struct Object { char c; Used e; };
constexpr const Object *first = nullptr;
constexpr Object object{};
enum InArray : char;
struct Element { char c; InArray e; };
constexpr const Element (*array)[2] = nullptr;
constexpr Element elements[2] = {};
static_assert(!first && object.c == 0 && !array && elements[1].c == 0);

enum __attribute__((aligned(8))) Used : char { U };
enum __attribute__((aligned(8))) InArray : char { I };

// A class first met behind a pointer inside another class, which points back.
enum Nested : char;
struct Inner;
struct Outer { Inner *inner; int n; };
struct Inner { char c; Nested e; Outer *back; };
constexpr Outer outer{nullptr, 1};
static_assert(outer.n == 1);
enum __attribute__((aligned(8))) Nested : char { N };

// An array object that no expression reads, after a pointer to an array.
enum Unread : char;
struct Row { char c; Unread e; };
constexpr const Row (*unread)[2] = nullptr;
constexpr Row unread_rows[2] = {};
enum __attribute__((aligned(8))) Unread : char { V };
