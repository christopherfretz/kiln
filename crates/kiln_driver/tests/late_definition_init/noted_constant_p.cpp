int late(int);
extern int s, r;
extern int arr[2];
int seen = [] { int volatile *p = &s, *q = &r, *a = arr; return *p * 100 + *q * 10 + a[1]; }();
int s = (1.0 / 0.0 > 0) + (__builtin_constant_p(late(1)) ? 1 : 2);
enum E { A, B };
int r = (int)(E)5 + __builtin_constant_p(late(1));
int arr[2] = {1.0 / 0.0 > 0, __builtin_constant_p(late(1)) ? 1 : 2};
int late(int x) { return x; }
int main() { return seen - 300; }
