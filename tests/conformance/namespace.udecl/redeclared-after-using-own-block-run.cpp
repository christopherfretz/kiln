// [over.match.viable]/2.3, [dcl.fct.default]/4: a block holds a
// using-declaration and a declaration of its own of the same function.
// Each scope has default arguments of its own; a call uses those of the
// scope that has one for every parameter left out, whichever of the two the
// block declares last. clang 22 and 19 and GCC 13, 14 and 16.1 agree
// (WP-5967, WP-5941).
//@ expect: run
//@ stdout: ok
extern "C" int printf(const char *, ...);
int failed;
void check(int line, int got, int want) {
  if (got != want)
    printf("line %d: got %d, want %d\n", line, got, want), ++failed;
}
#define CHECK(got, want) check(__LINE__, got, want)

int of_namespace(int, int = 7);
int of_namespace(long);
int of_block(int, int);
int of_block(long);
int before(int, int);
int before(long);
int alone(int, int = 7);
int both(int, int = 7);

int main() {
  {
    using ::of_namespace;
    int of_namespace(int, int);
    CHECK(of_namespace(0), 7);
  }
  {
    using ::of_block;
    int of_block(int, int = 7);
    CHECK(of_block(0), 7);
  }
  {
    int before(int, int = 7);
    using ::before;
    CHECK(before(0), 7);
  }
  {
    using ::alone;
    int alone(int, int);
    CHECK(alone(0), 7);
  }
  {
    // Ill-formed, accepted by all of them (docs/status/deviations.md).
    int both(int, int = 6);
    using ::both;
    CHECK(both(0), 6);
  }
  if (!failed)
    printf("ok\n");
  return failed != 0;
}
int of_namespace(int, int b) { return b; }
int of_namespace(long) { return 2; }
int of_block(int, int b) { return b; }
int of_block(long) { return 2; }
int before(int, int b) { return b; }
int before(long) { return 2; }
int alone(int, int b) { return b; }
int both(int, int b) { return b; }
