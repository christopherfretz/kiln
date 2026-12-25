// [class.local], [class.nest]/3: as member-class-defined-later-run.cpp, with a
// member class of the later-defined class, another class of the same name in the
// block, and a generic lambda (WP-5792). g++ 13, 14 and 16.1 give these values;
// clang 19 and 22 reject `nested` and `same_name`, clang 22 also `lambda`; kiln
// rejected all three.
//@ expect: run
//@ skip(clang): clang rejects valid definitions of a local class's member class
//@ stdout: nested=43 same_name=12 lambda=6
extern "C" int printf(const char *, ...);
template <class T> int nested(T) {
  struct L { struct F; F *p; int h(); };
  struct L::F { struct G; T m() { return 3; } };
  struct L::F::G { static int s() { return 4; } };
  return L::F::G::s() * 10 + (int)typename L::F{}.m();
}
template <class T> int same_name(T) {
  struct L { struct F; };
  struct F { int v = 1; };
  struct L::F { int v = 2; };
  return F{}.v * 10 + typename L::F{}.v;
}
template <class T> int lambda(T) {
  return [](auto) {
    struct L { struct F; };
    struct L::F { T a = 6; };
    return typename L::F{}.a;
  }(0);
}
int main() {
  printf("nested=%d same_name=%d lambda=%d\n", nested(0), same_name(0), lambda(0));
}
