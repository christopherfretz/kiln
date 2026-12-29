extern "C" {
int alias_fn();
int target() { return 1; }
int call() { return alias_fn(); }
int alias_fn() __attribute__((alias("target"), used));
}
