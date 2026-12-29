struct S {
  __attribute__((used, visibility("default"))) void f();
};
void S::f() {}
