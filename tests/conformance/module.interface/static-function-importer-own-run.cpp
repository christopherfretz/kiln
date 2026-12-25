// [temp.point], [module.context]/1: the module's unit calls its own `static`
// function through a template, and an importer with a `static` function of its
// own with the same parameters imports the module (WP-6408).
//@ expect: run
//@ std: c++20
//@ module: sfio=Inputs/static-function-importer-own.cppm
//@ stdout: 1 5
import sfio;
extern "C" int printf(const char *, ...);
static int g(E &) { return 5; }
int main() {
  E e;
  printf("%d %d\n", in(), g(e));
}
