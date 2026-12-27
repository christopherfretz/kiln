// [dcl.struct.bind]/1: `auto [a, b] = (C[2]){1, 2};` and `= CA{1, 2}` make each
// element once and destroy it once; nothing is copied, unlike for an lvalue
// array (WP-6319). This is the run at -O0; the other file is the same at -O2.
//@ expect: run
//@ std: c++17
//@ args: -O0
//@ stdout: literal: made 2, copied 0, destroyed 2
//@ stdout: list: made 2, copied 0, destroyed 2
//@ stdout: parentheses: made 4, copied 0, destroyed 4
//@ stdout: reference: made 2, copied 0, destroyed 2
//@ stdout: aggregate elements: made 4, copied 0, destroyed 4
//@ stdout: loop of three: made 6, copied 0, destroyed 6
//@ stdout: template: made 4, copied 0, destroyed 4
//@ stdout: the second element throws: made 1, copied 0, destroyed 1
//@ stdout: the block throws: made 2, copied 0, destroyed 2
//@ stdout: an lvalue: made 2, copied 2, destroyed 4
extern "C" int printf(const char *, ...);

int made, copied, destroyed, wrong;

// Each object knows its own address: one that is copied bytewise, destroyed
// twice or destroyed without having been made is counted in `wrong`.
struct C {
  int v;
  const C *self;
  C(int x) : v(x), self(this) {
    if (x < 0)
      throw 1;
    ++made;
  }
  C(const C &o) : v(o.v), self(this) { ++copied; }
  ~C() {
    ++destroyed;
    if (self != this)
      ++wrong;
    self = nullptr;
  }
};
struct A {
  C x, y;
};
typedef C CA[2];
typedef A AA[2];

int report(const char *name) {
  printf("%s: made %d, copied %d, destroyed %d", name, made, copied, destroyed);
  if (wrong)
    printf(", wrong %d", wrong);
  printf("\n");
  made = copied = destroyed = wrong = 0;
  return 0;
}

void check(const C &a, const C &b) {
  if (a.v != 1 || b.v != 2 || a.self != &a || b.self != &b || &a + 1 != &b)
    ++wrong;
}

void literal() {
  auto [a, b] = (C[2]){1, 2};
  check(a, b);
}
void list() {
  auto [a, b] = CA{1, 2};
  check(a, b);
}
void parentheses() {
  auto [a, b]((C[2]){1, 2});
  check(a, b);
  auto [c, d] = (CA{1, 2});
  check(c, d);
}
void reference() {
  const auto &[a, b] = (C[2]){1, 2};
  check(a, b);
}
void aggregates() {
  auto [a, b] = AA{{1, 2}, {1, 2}};
  check(a.x, a.y);
  check(b.x, b.y);
}
void loop() {
  for (int i = 0; i < 3; ++i) {
    auto [a, b] = (C[2]){1, 2};
    check(a, b);
  }
}
template <class T> void dependent() {
  typedef T TA[2];
  auto [a, b] = (T[2]){1, 2};
  check(a, b);
  auto [c, d] = TA{1, 2};
  check(c, d);
}
void element_throws() {
  try {
    auto [a, b] = (C[2]){1, -1};
    check(a, b);
  } catch (int) {
  }
}
void block_throws() {
  try {
    auto [a, b] = CA{1, 2};
    check(a, b);
    throw 1;
  } catch (int) {
  }
}
void lvalue() {
  C x[2] = {1, 2};
  auto [a, b] = x;
  check(a, b);
}

int main() {
  literal(), report("literal");
  list(), report("list");
  parentheses(), report("parentheses");
  reference(), report("reference");
  aggregates(), report("aggregate elements");
  loop(), report("loop of three");
  dependent<C>(), report("template");
  element_throws(), report("the second element throws");
  block_throws(), report("the block throws");
  lvalue(), report("an lvalue");
}
