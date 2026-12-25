// [dcl.fct.default]/4: a default argument given in one block is not redefined
// by one given in a sibling block, an inner block or a lambda's body. Every
// call uses the default of its own block.
//@ expect: run
//@ stdout: 12 13 14 15 1 2 3 4 5 6 7 8 9 8 4 11 9 8 8 11 21 22 23 22
extern "C" int printf(const char *, ...);
int pick(int, int b) { return b; }

void siblings() {
  { int pick(int, int = 12); printf("%d ", pick(0)); }
  { int pick(int, int = 13); printf("%d ", pick(0)); }
}
void nested() {
  int pick(int, int = 14);
  printf("%d ", pick(0));
  { int pick(int, int = 15); printf("%d ", pick(0)); }
}

// Every statement that opens a scope (a condition and the block under it:
// block-scopes-condition-run.cpp).
void statements(int n) {
  int pick(int, int = 1);
  printf("%d ", pick(0));
  if (int pick(int, int = 2); n) printf("%d ", pick(0));
  if (n) { int pick(int, int = 3); printf("%d ", pick(0)); }
  for (int pick(int, int = 4); n; n = 0) printf("%d ", pick(0));
  for (n = 1; n; n = 0) { int pick(int, int = 5); printf("%d ", pick(0)); }
  switch (n) { default: int pick(int, int = 6); printf("%d ", pick(0)); }
  if (n) int pick(int, int = 0); else int pick(int, int = 0);
  try { int pick(int, int = 7); throw pick(0); }
  catch (int e) { int pick(int, int = 8); printf("%d %d ", e, pick(0)); }
  auto lambda = [] { int pick(int, int = 9); return pick(0); };
  printf("%d ", lambda());
}

template <class T> void in_template() {
  { int pick(int, int = 8); printf("%d ", pick(0)); }
  { int pick(T, T = sizeof(T)); printf("%d ", pick(T(0))); }
  int pick(T, T = 11);
  printf("%d ", pick(T(0)));
  { int pick(T, T = 9); printf("%d ", pick(T(0))); }
}
template <> void in_template<long>() {
  { int pick(int, int = 8); printf("%d ", pick(0)); }
  { int pick(int, int = 8); printf("%d ", pick(0)); }
  int pick(int, int = 11);
  printf("%d ", pick(0));
}

// A local class's friend names the declaration of its block.
void local_class() {
  int pick(int, int = 21);
  struct Outer {
    friend int pick(int, int);
    int own() { return pick(0); }
    int other() { int pick(int, int = 22); return pick(0); }
  };
  printf("%d %d ", Outer().own(), Outer().other());
  { int pick(int, int = 23); printf("%d ", pick(0)); }
  printf("%d\n", Outer().other());
}

int main() {
  siblings();
  nested();
  statements(1);
  in_template<int>();
  in_template<long>();
  local_class();
}
