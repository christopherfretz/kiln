// init-capture-extended-temporary-pch-run.cpp through a module file.
//@ expect: run
//@ std: c++20
//@ module: init_capture_extended=Inputs/init-capture-extended.cppm
extern "C" int printf(const char *, ...);
import init_capture_extended;
int arr[con()];
int main() {
  static_assert(con() == 3);
  printf("%d %d %d %d ", dyn(), con(), ref(), (int)(sizeof arr / sizeof(int)));
  int n = local();
  printf("%d ", n);
  n = inst(6);
  printf("%d main\n", n);
}
