// [class.derived.general]
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): clang stops at the local variable

template<class T> struct B {};
int main() {
  int B = 0;
  struct D : B<int> {};
  return B;
}
