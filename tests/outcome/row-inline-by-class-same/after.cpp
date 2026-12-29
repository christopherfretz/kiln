struct S {
  __attribute__((used, visibility("default"))) inline void f();
};
void S::f() {}
