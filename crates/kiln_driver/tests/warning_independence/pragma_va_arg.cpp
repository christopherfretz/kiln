// args: -std=c++20
// expect: accepted
// twin: no (without the pragma the program is rejected)
#pragma GCC diagnostic ignored "-Wnon-pod-varargs"
struct N {
  N(const N &);
  ~N();
  int v;
};
int f(int n, ...) {
  __builtin_va_list ap;
  __builtin_va_start(ap, n);
  int r = __builtin_va_arg(ap, N).v;
  __builtin_va_end(ap);
  return r;
}
