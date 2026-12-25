// [class.union.general]/2, [class.copy.ctor]/14: the active members of the
// unions of an array, wherever the evaluator walks them: in a copy, in zero-
// and value-initialization, at the end of a lifetime, and in a constant read
// again; for arrays of unions, of classes with one, of arrays, and arrays in
// classes in arrays.
//@ std: c++20
//@ expect: run
//@ stdout: ok
extern "C" int puts(const char *);
inline void *operator new(decltype(sizeof 0), void *p) noexcept { return p; }
namespace std {
using size_t = decltype(sizeof 0);
template <class T> struct allocator {
  constexpr T *allocate(size_t n) { return static_cast<T *>(::operator new(n * sizeof(T))); }
  constexpr void deallocate(T *p, size_t) { ::operator delete(p); }
};
template <class T, class... A> constexpr T *construct_at(T *p, A &&...a) {
  return ::new (static_cast<void *>(p)) T(static_cast<A &&>(a)...);
}
}
union U { int i; char c; };
struct S { int before; U u[2]; int after; };

// Copies of an array object (a structured binding, a captured array).
constexpr int copy_array() {
  U a[3] = {{1}, {2}, {3}};
  a[1].c = 'x';
  auto [p, q, r] = a;
  auto f = [a] { return a[1].c - 'x' + a[2].i; };
  return p.i + (q.c == 'x') + r.i + f();
}
static_assert(copy_array() == 8);
constexpr int copy_array_of_arrays() {
  U a[2][2] = {{{1}, {2}}, {{3}, {4}}};
  a[1][0].c = 'y';
  auto [p, q] = a;
  return p[1].i + (q[0].c == 'y') + q[1].i;
}
static_assert(copy_array_of_arrays() == 7);
constexpr int copy_array_in_class_in_array() {
  S a[2] = {{1, {{2}, {3}}, 4}, {5, {{6}, {7}}, 8}};
  a[1].u[1].c = 'z';
  auto [p, q] = a;
  S one = a[1];
  return p.u[1].i + q.u[0].i + (q.u[1].c == 'z') + (one.u[1].c == 'z') + one.u[0].i;
}
static_assert(copy_array_in_class_in_array() == 17);

// The union is in a direct base of the element.
struct Base { int before; U u; };
struct Derived : Base { int after; };
constexpr int copy_array_of_derived() {
  Derived a[2] = {{{1, {2}}, 3}, {{4, {5}}, 6}};
  a[1].u.c = 'b';
  auto [p, q] = a;
  Derived one = a[1];
  return p.u.i + (q.u.c == 'b') + (one.u.c == 'b') + q.after;
}
static_assert(copy_array_of_derived() == 10);

// A copy of whole arrays, element array by element array.
constexpr int moved_arrays() {
  S a[2][2] = {}, b[2][2] = {};
  a[1][0].u[1].c = 'm';
  __builtin_memmove(&b, &a, sizeof a);
  return (a[1][0].u[1].c == 'm') + (b[1][0].u[1].c == 'm') + b[1][1].u[1].i;
}
static_assert(moved_arrays() == 2);

// Initialization makes the first member of each active.
constexpr int zeroed() {
  S a[2] = {};
  U b[2][2]{};
  S *p = new S[3]();
  int r = a[1].u[1].i + b[1][1].i + p[2].u[1].i;
  p[2].u[1].c = 'a';
  r += p[2].u[1].c == 'a';
  delete[] p;
  return r;
}
static_assert(zeroed() == 1);

// A second array object in the memory of a first one: no active member stays.
constexpr int allocated(int n) {
  int r = 0;
  for (int k = 0; k < 3; ++k) {
    std::allocator<U> al;
    U *p = al.allocate(n);
    for (int i = 0; i < n; ++i) std::construct_at(p + i, U{i});
    p[1].c = 'b';
    r += p[0].i + (p[1].c == 'b') + p[2].i;
    for (int i = 0; i < n; ++i) (p + i)->~U();
    std::construct_at(p + 1, U{5});
    r += p[1].i;
    (p + 1)->~U();
    al.deallocate(p, n);
    U *q = new U[n];
    q[2].c = 'c';
    r += q[2].c == 'c';
    delete[] q;
  }
  return r;
}
static_assert(allocated(3) == 27);

// The lifetime of an array ended and begun again: the old member is gone.
using Three = U[3];
constexpr bool destroyed_array() {
  union Holder { Three a; int other; constexpr Holder() : a{{1}, {2}, {3}} {} } h;
  h.a[1].c = 'd';
  h.other = 4;
  h.a[0].i = 6;
  return h.a[0].i == 6;
}
static_assert(destroyed_array());

// Constants: an array of unions read again, copied, and pointed into.
constexpr U make(char c) { U u{0}; u.c = c; return u; }
constexpr U table[4] = {{1}, make('e'), {3}, make('f')};
constexpr U grid[2][2] = {{{1}, make('g')}, {make('h'), {4}}};
constexpr S classes[2] = {{1, {{2}, make('i')}, 3}, {4, {make('j'), {5}}, 6}};
static_assert(table[1].c == 'e' && table[2].i == 3 && table[3].c == 'f');
static_assert(grid[0][1].c == 'g' && grid[1][0].c == 'h' && grid[1][1].i == 4);
static_assert(classes[0].u[1].c == 'i' && classes[1].u[0].c == 'j' && classes[1].u[1].i == 5);
constexpr int from_constants() {
  auto [a, b] = classes;
  auto [c, d, e, f] = table;
  return (a.u[1].c == 'i') + (b.u[0].c == 'j') + b.u[1].i + (d.c == 'e') + (f.c == 'f') + e.i;
}
static_assert(from_constants() == 12);

int main() {
  int n = 3;
  bool ok = copy_array() == 8 && copy_array_of_arrays() == 7 &&
            copy_array_in_class_in_array() == 17 &&
            copy_array_of_derived() == 10 && moved_arrays() == 2 && zeroed() == 1 && allocated(n) == 27 &&
            from_constants() == 12;
  puts(ok ? "ok" : "wrong");
}
