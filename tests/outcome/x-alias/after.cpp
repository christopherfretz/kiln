namespace app {
int target() { return 1; }
struct S { S(); int v; };
S::S() : v(2) {}
}
int other() { return 2; }
extern "C" int (*resolve())() { return other; }
int updated() __attribute__((alias("_ZN3app6targetEv")));
int stale() __attribute__((alias("_ZN3old6targetEv")));
int changed() __attribute__((alias("_Z5otherv")));
int unnamed() __attribute__((alias("no_such_symbol")));
int fixed() __attribute__((alias("_Z5otherv")));
void constructor(void*) __attribute__((alias("_ZN3app1SC1Ev")));
void variant(void*) __attribute__((alias("_ZN3app1SC2Ev")));
int chosen() __attribute__((ifunc("resolve")));
int call() { return updated() + stale(); }
