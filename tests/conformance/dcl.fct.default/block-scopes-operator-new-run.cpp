// [dcl.fct.default]/4: default arguments of an allocation function declared in
// a block. The second declaration of the outer block takes the default of the
// first; the inner block has its own. An operator's name is not found where an
// identifier is, so this is a search of its own.
//@ expect: run
//@ stdout: <1><7>
extern "C" int printf(const char *, ...);
void *operator new(__SIZE_TYPE__, short, int b) {
  printf("<%d>", b);
  static char x[64];
  return x;
}
int main() {
  void *operator new(__SIZE_TYPE__, short, int = 1);
  void *operator new(__SIZE_TYPE__, short, int);
  operator new(4, short(2));
  {
    void *operator new(__SIZE_TYPE__, short, int = 7);
    operator new(4, short(2));
  }
  printf("\n");
}
