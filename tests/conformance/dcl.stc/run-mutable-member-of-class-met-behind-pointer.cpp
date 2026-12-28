// [dcl.stc]/9, [expr.const]/5: a mutable member of a constexpr object can
// change at run time, so a load of it is never folded to its initial value.
// Here a member of the class points (or refers) to a type that holds the
// class by value: an array of it, a class with a member, a member array or
// a base class of it. That type is met while the class itself is being laid
// out for the first constant evaluation, and has the mutable member all the
// same.
//@ std: c++20
//@ expect: run
//@ stdout: 5 6 7 | 8 9 10 11 | 12 13 14 | 15 16 | 17 18
extern "C" int printf(const char *, ...);

struct Node { Node (*kids)[2] = nullptr; mutable int hits = 0; };
constexpr Node nodes[2] = {};

struct Ref { Ref (&kids)[2]; mutable int hits = 2; };
extern Ref refs_v[2];
constexpr Ref refs[2] = {{refs_v}, {refs_v}};
Ref refs_v[2] = {{refs_v}, {refs_v}};

template <class T> struct Tree { Tree (*sub)[3] = nullptr; mutable T hits = 0; };
constexpr Tree<int> trees[3] = {};

struct Member; struct Array; struct Derived; struct Grid;
struct Part {
  Member *m = nullptr;
  Array *a = nullptr;
  Derived *d = nullptr;
  Grid **g = nullptr;
  mutable int hits = 0;
};
struct Member { Part p; int k = 1; };
struct Array { Part p[2]; int k = 1; };
struct Derived : Part { int k = 1; };
struct Grid { Array rows[2]; };
constexpr Part part{};
static_assert(part.m == nullptr);
constexpr Member member{};
constexpr Array array{};
constexpr Derived derived{};
constexpr Grid grid{};

template <class T> struct Owner;
template <class T> struct Item { Owner<T> *owner = nullptr; mutable T hits = 0; };
template <class T> struct Owner { Item<T> first, rest[2]; };
constexpr Item<long> item{};
static_assert(item.owner == nullptr && sizeof(Owner<long>) == 48);
constexpr Owner<long> owner{};
constexpr Owner<long> owners[2] = {};

struct Deep;
struct Low { Deep *up = nullptr; mutable int hits = 0; };
struct Mid { Low low; Deep *up = nullptr; };
struct Deep { Mid mid[2]; Deep *next = nullptr; };
constexpr Low low{};
static_assert(low.up == nullptr);
constexpr Deep deep{};
constexpr Deep deeps[2] = {};

// Both named in constant expressions while they are incomplete, and no
// constant expression between their definitions.
struct Inner; struct Outer;
constexpr Inner *inner_p = nullptr;
constexpr Outer (*outer_p)[2] = nullptr;
static_assert(inner_p == nullptr && outer_p == nullptr);
struct Inner { Outer (*up)[2]; mutable int hits; };
struct Outer { Inner in; };
constexpr Outer outer{};
constexpr Outer outers[2] = {};

int main() {
  nodes[1].hits = 5, refs[1].hits = 6, trees[2].hits = 7;
  printf("%d %d %d | ", nodes[1].hits, refs[1].hits, trees[2].hits);
  member.p.hits = 8, array.p[1].hits = 9, derived.hits = 10, grid.rows[1].p[1].hits = 11;
  printf("%d %d %d %d | ", member.p.hits, array.p[1].hits, derived.hits, grid.rows[1].p[1].hits);
  owner.first.hits = 12, owner.rest[1].hits = 13, owners[1].rest[0].hits = 14;
  printf("%d %d %d | ", int(owner.first.hits), int(owner.rest[1].hits), int(owners[1].rest[0].hits));
  deep.mid[1].low.hits = 15, deeps[1].mid[0].low.hits = 16;
  printf("%d %d | ", deep.mid[1].low.hits, deeps[1].mid[0].low.hits);
  outer.in.hits = 17, outers[1].in.hits = 18;
  printf("%d %d\n", outer.in.hits, outers[1].in.hits);
}
