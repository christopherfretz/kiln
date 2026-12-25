// init-capture-extended-temporary-pch-run.cpp through the module's
// declaration image (`-fkiln-bmi-image`).
//@ expect: run
//@ std: c++20
//@ module: init_capture_extended=Inputs/init-capture-extended.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
//@ stdout: 1 3 4 3 l ~5
//@ stdout: 5 t ~6
//@ stdout: 6 main
//@ stdout: ~4
//@ stdout: ~1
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
