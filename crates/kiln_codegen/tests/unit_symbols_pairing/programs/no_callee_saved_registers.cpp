// An attribute that only g++ knows, and writes into types.
typedef int *Fn(const char *, ...) __attribute__((__no_callee_saved_registers__));
typedef int Fi(int) __attribute__((__no_callee_saved_registers__));
typedef int Ob __attribute__((__no_callee_saved_registers__));
void takes(Fn *) {}
void object(Ob *) {}
void plain() {}
template <class T> int t(T *) { return 1; }
template <class T> static int st(T *) { return 1; }
int use(Fi *f, Ob *o) { return t(f) + t(o) + st(f) + st(o) + st((int (*)(int))nullptr) + st("a"); }
