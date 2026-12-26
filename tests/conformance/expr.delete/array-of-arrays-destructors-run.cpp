// [expr.delete]/6: `delete[]` of an array of arrays destroys every class
// object in it, not one per row, "in order of decreasing address (that is,
// in reverse order of the completion of their constructor)". Each form is
// evaluated twice, as a constant and at run time, and the two must agree.
// Every object records the position it was created at; its destructor
// appends that position to the log.
//@ expect: run
//@ stdout: two dimensions 4
//@ stdout: three dimensions 4 12
//@ stdout: alias 4 6
//@ stdout: pointer to array 6
//@ stdout: cv-qualified 4 4 4 4 4
//@ stdout: dependent 4 4 4 4 4 4
//@ stdout: run-time bound 0 2 6 12
//@ stdout: subobject destructors 4
//@ stdout: trivial destructor 10
extern "C" int printf(const char *, ...);

struct Log {
  int made = 0, gone = 0;
  int order[16] = {};
  // The number of objects destroyed, or -1 if any was destroyed out of turn
  // or not at all.
  constexpr int result() const {
    if (gone != made) return -1;
    for (int i = 0; i < gone; ++i)
      if (order[i] != made - 1 - i) return -1;
    return gone;
  }
};

struct Y {
  Log *log = nullptr;
  int id = -1;
  constexpr Y() {}
  constexpr Y(Log *l) : log(l), id(l->made++) {}
  constexpr ~Y() { log->order[log->gone++] = id; }
};

constexpr int two() {
  Log l;
  auto p = new Y[2][2]{{&l, &l}, {&l, &l}};
  if (p[0][1].id != 1 || p[1][0].id != 2) return -2;
  delete[] p;
  return l.result();
}
static_assert(two() == 4);

constexpr int three_one_row() {
  Log l;
  auto p = new Y[1][2][2]{{{&l, &l}, {&l, &l}}};
  delete[] p;
  return l.result();
}
static_assert(three_one_row() == 4);

constexpr int three() {
  Log l;
  auto p = new Y[2][3][2]{{{&l, &l}, {&l, &l}, {&l, &l}}, {{&l, &l}, {&l, &l}, {&l, &l}}};
  if (p[0][2][1].id != 5 || p[1][0][0].id != 6) return -2;
  delete[] p;
  return l.result();
}
static_assert(three() == 12);

using A = Y[2];
constexpr int alias() {
  Log l;
  A *p = new A[2]{{&l, &l}, {&l, &l}};
  delete[] p;
  return l.result();
}
static_assert(alias() == 4);

template <class T> using Row = T[3];
constexpr int alias_template() {
  Log l;
  Row<Y> *p = new Row<Y>[2]{{&l, &l, &l}, {&l, &l, &l}};
  delete[] p;
  return l.result();
}
static_assert(alias_template() == 6);

// The operand's type is written out, and the pointer passed on.
constexpr void destroy(Y (*p)[3]) { delete[] p; }
constexpr int pointer_to_array() {
  Log l;
  destroy(new Y[2][3]{{&l, &l, &l}, {&l, &l, &l}});
  return l.result();
}
static_assert(pointer_to_array() == 6);

// Rows of cv-qualified objects: qualified in the new-expression, by the
// conversion of the pointer, and through an alias.
constexpr int const_rows() {
  Log l;
  const Y (*p)[2] = new const Y[2][2]{{&l, &l}, {&l, &l}};
  delete[] p;
  return l.result();
}
static_assert(const_rows() == 4);

constexpr int volatile_rows() {
  Log l;
  volatile Y (*p)[2] = new volatile Y[2][2]{{&l, &l}, {&l, &l}};
  delete[] p;
  return l.result();
}
static_assert(volatile_rows() == 4);

constexpr int added_const() {
  Log l;
  const Y (*p)[2] = new Y[2][2]{{&l, &l}, {&l, &l}};
  delete[] p;
  return l.result();
}
static_assert(added_const() == 4);

using CA = const Y[2];
constexpr int alias_of_const() {
  Log l;
  auto p = new CA[2]{{&l, &l}, {&l, &l}};
  delete[] p;
  return l.result();
}
static_assert(alias_of_const() == 4);

constexpr int const_alias() {
  Log l;
  const A *p = new const A[2]{{&l, &l}, {&l, &l}};
  delete[] p;
  return l.result();
}
static_assert(const_alias() == 4);

// In a template: a dependent element type, a dependent row type, and a
// template argument that is itself the row.
template <class T> constexpr int dependent() {
  Log l;
  auto p = new T[2][2]{{&l, &l}, {&l, &l}};
  delete[] p;
  return l.result();
}
static_assert(dependent<Y>() == 4);
static_assert(dependent<const Y>() == 4);

template <class T> struct W { using row = T[2]; };
template <class T> constexpr int dependent_row() {
  Log l;
  auto p = new typename W<T>::row[2]{{&l, &l}, {&l, &l}};
  delete[] p;
  return l.result();
}
static_assert(dependent_row<Y>() == 4);
static_assert(dependent_row<const Y>() == 4);

template <class T> constexpr int argument_is_row() {
  Log l;
  auto p = new T[2]{{&l, &l}, {&l, &l}};
  delete[] p;
  return l.result();
}
static_assert(argument_is_row<A>() == 4);
static_assert(argument_is_row<const A>() == 4);

// The first bound is a function parameter, 0 included. The objects are
// default-initialized and entered in the log afterwards.
constexpr int bound(int n) {
  Log l;
  auto p = new Y[n][2];
  for (int i = 0; i < n; ++i)
    for (int j = 0; j < 2; ++j) {
      p[i][j].log = &l;
      p[i][j].id = l.made++;
    }
  delete[] p;
  return l.result();
}
static_assert(bound(0) == 0);
static_assert(bound(1) == 2);
static_assert(bound(3) == 6);

constexpr int bound_three(int n) {
  Log l;
  auto p = new Y[n][3][2];
  for (int i = 0; i < n; ++i)
    for (int j = 0; j < 3; ++j)
      for (int k = 0; k < 2; ++k) {
        p[i][j][k].log = &l;
        p[i][j][k].id = l.made++;
      }
  delete[] p;
  return l.result();
}
static_assert(bound_three(0) == 0);
static_assert(bound_three(2) == 12);

// An implicit destructor that destroys a member and a base.
struct M { Y y; };
struct D : M {};
constexpr int subobjects() {
  Log l;
  auto p = new D[2][2]{{{{&l}}, {{&l}}}, {{{&l}}, {{&l}}}};
  delete[] p;
  return l.result();
}
static_assert(subobjects() == 4);

// Control: nothing to run for a trivial destructor.
struct T { int v; };
constexpr int trivial(int n) {
  auto p = new T[n][2];
  int sum = 0;
  for (int i = 0; i < n; ++i)
    for (int j = 0; j < 2; ++j) p[i][j].v = i * 2 + j + 1;
  for (int i = 0; i < n; ++i) sum += p[i][0].v + p[i][1].v;
  delete[] p;
  return sum;
}
static_assert(trivial(2) == 10);
static_assert(trivial(0) == 0);

int main() {
  // Called through volatile pointers: evaluated by the emitted code.
  int (*volatile f)() = two;
  printf("two dimensions %d\n", f());
  f = three_one_row;
  printf("three dimensions %d", f());
  f = three;
  printf(" %d\n", f());
  f = alias;
  printf("alias %d", f());
  f = alias_template;
  printf(" %d\n", f());
  f = pointer_to_array;
  printf("pointer to array %d\n", f());
  int (*volatile cv[])() = {const_rows, volatile_rows, added_const, alias_of_const, const_alias};
  printf("cv-qualified");
  for (auto h : cv) printf(" %d", h());
  int (*volatile dep[])() = {dependent<Y>, dependent<const Y>, dependent_row<Y>,
                             dependent_row<const Y>, argument_is_row<A>, argument_is_row<const A>};
  printf("\ndependent");
  for (auto h : dep) printf(" %d", h());
  printf("\n");
  int (*volatile g)(int) = bound;
  printf("run-time bound %d %d %d", g(0), g(1), g(3));
  g = bound_three;
  printf(" %d\n", g(2));
  f = subobjects;
  printf("subobject destructors %d\n", f());
  g = trivial;
  printf("trivial destructor %d\n", g(2));
}
