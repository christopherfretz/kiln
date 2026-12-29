namespace app {
int a;
int f() { return 1; }
int (*choose())() { return f; }
}
extern int v __attribute__((alias("_ZN3app1aE")));
int g() __attribute__((alias("_ZN3app1fEv")));
int h() __attribute__((ifunc("_ZN3app6chooseEv")));
