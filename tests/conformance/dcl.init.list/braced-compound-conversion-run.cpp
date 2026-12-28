// [class.temporary]/4: the result of the user-defined conversion is the
// compound literal's object. It must be destroyed exactly once (WP-6441).
//@ expect: run
//@ std: c++17
//@ stdout: 1 1 1 1
extern "C" int printf(const char *, ...);
int destroyed;
struct C {
  int v;
  C(int x) : v(x) {}
  C(const C &) = delete;
  ~C() { ++destroyed; }
};
struct W { int v; operator C() const { return C(v); } };
template<class> int read(int i) { return ((C){W{i}}).v; }
int main() {
  int a = ((C){W{1}}).v;
  int first = destroyed;
  destroyed = 0;
  int b = read<int>(1);
  printf("%d %d %d %d\n", a, first, b, destroyed);
}
