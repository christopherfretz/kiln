// [dcl.init.list]/3.7: a closure type is not an aggregate, so `auto
// l{lambda}` considers its constructors; the closure whose reference
// init-capture binds the temporary is then a temporary itself, and what it
// binds dies with the full-expression. clang 19 and 22 do the same,
// whatever is captured first.
//@ expect: run
//@ std: c++20
//@ xfail(gcc): GCC 16.1 initializes the variable from the lambda-expression directly and extends the temporary
//@ stdout: ~1 x ~20 |
//@ stdout: ~2 x ~20 |
extern "C" int printf(const char *, ...);
int made, gone, twice;
struct Y {
  int v;
  Y *self;
  Y(int v) : v(v), self(this) { ++made; }
  Y(const Y &o) : v(o.v), self(this) { ++made; }
  ~Y() {
    if (self != this) ++twice;
    self = nullptr;
    ++gone;
    printf("~%d ", v);
  }
};
Y mk(int i) { return Y(i); }
int main() {
  {
    auto l{[&z = static_cast<const Y &>(mk(1))] {}};
    Y b(20);
    printf("x ");
  }
  printf("|\n");
  {
    auto l{[n = 1, &z = static_cast<const Y &>(mk(2))] {}};
    Y b(20);
    printf("x ");
  }
  printf("|\n");
}
