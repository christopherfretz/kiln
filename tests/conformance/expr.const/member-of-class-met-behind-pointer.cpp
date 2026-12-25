// [expr.const]/5.9, [dcl.type.cv]/4: a constant expression neither reads a
// mutable member of an object whose lifetime began outside it, nor modifies
// a const member. Both hold through an array of the class, or a class that
// holds it, that a member of the class points to (so the type is met while
// the class is being laid out). [class.union.general]/2: nor does it read an
// inactive member of a union in an array first named before the union is
// complete.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 27:15 error "constexpr variable 'cache' must be initialized by a constant expression"
//@ diag: 27:23 note "read of mutable member 'cache' is not allowed in a constant expression"
//@ diag: 23:65 note "declared here"
//@ diag: 39:15 error "constexpr variable 'changed' must be initialized by a constant expression"
//@ diag: 36:36 note "modification of object of const-qualified type 'const int' is not allowed in a constant expression"
//@ diag: 39:25 note "in call to 'change()'"
//@ diag: 48:15 error "constexpr variable 'changed_element' must be initialized by a constant expression"
//@ diag: 45:30 note "modification of object of const-qualified type 'const int' is not allowed in a constant expression"
//@ diag: 48:33 note "in call to 'change_element()'"
//@ diag: 59:15 error "constexpr variable 'read' must be initialized by a constant expression"
//@ diag: 57:19 note "read of member 'i' of union with active member 'c' is not allowed in a constant expression"
//@ diag: 59:22 note "in call to 'inactive()'"
template <class T> struct Tree { Tree (*sub)[2]; T v; mutable T cache; };
constexpr Tree<int> t0{nullptr, 1, 2};
constexpr Tree<int> t[2]{{nullptr, 1, 2}, {nullptr, 3, 4}};
constexpr int value = t[1].v;
constexpr int cache = t[1].cache;

struct Row;
struct Cell { Row *row; const int id; constexpr Cell() : row(nullptr), id(3) {} };
struct Row { Cell cells[2]; };
constexpr Cell cell;
static_assert(cell.row == nullptr);
constexpr int change() {
  Row r;
  const_cast<int &>(r.cells[1].id) = 7;
  return r.cells[1].id;
}
constexpr int changed = change();

struct Plain { Plain (*kids)[2]; const int id; constexpr Plain() : kids(nullptr), id(3) {} };
constexpr Plain plain;
constexpr int change_element() {
  Plain p[2];
  const_cast<int &>(p[1].id) = 7;
  return p[1].id;
}
constexpr int changed_element = change_element();

struct Word;
constexpr Word (*early)[2] = nullptr;
static_assert(early == nullptr);
struct Word { union { int i; char c; }; constexpr Word() : i(4) {} };
constexpr int inactive() {
  Word a[2];
  a[1].c = 9;
  return a[0].i + a[1].i;
}
constexpr int read = inactive();
