namespace old {
int a;
int f() { return 1; }
int (*choose())() { return f; }
}
extern int v __attribute__((alias("_ZN3old1aE")));
int g() __attribute__((alias("_ZN3old1fEv")));
int h() __attribute__((ifunc("_ZN3old6chooseEv")));
