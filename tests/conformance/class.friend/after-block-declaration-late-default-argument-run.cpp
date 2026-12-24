// [dcl.fct.default]/4, [basic.link]/8: the block-scope declaration has a default
// argument, and the friend definition that `Holder<int>` instantiates later has
// none. The call in the block uses the block's default argument and reaches the
// friend's definition. WP-6014.
//@ expect: run
//@ stdout: 5
extern "C" int printf(const char *, ...);
struct Token {};
template <class U> auto run(U) { int ready(Token, int = 5); return ready(Token{}); }
constexpr int size = sizeof(run(1));
template <class T> struct Holder { friend int ready(Token, int n) { return n; } };
Holder<int> holder;
int main() {
  printf("%d\n", run(1));
}
