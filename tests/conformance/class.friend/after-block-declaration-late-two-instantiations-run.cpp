// [basic.link]/8, [class.friend]/4: two specializations of a class template
// whose friend definitions differ in a parameter type define two functions, and
// each redeclares the block-scope declaration of its type in an earlier
// instantiated body. The program links only when each body is joined to its own
// friend. The sibling after-block-declaration-late-call-run.cpp has one
// specialization. WP-6014.
//@ expect: run
//@ stdout: 40 80
extern "C" int printf(const char *, ...);
struct Token {};
template <class U> auto run(U u) { int ready(Token, U); return ready(Token{}, u); }
constexpr int size = sizeof(run(1)) + sizeof(run(1L));
template <class T> struct Holder { friend int ready(Token, T) { return 10 * sizeof(T); } };
Holder<int> of_int;
Holder<long> of_long;
int main() {
  printf("%d %d\n", run(1), run(1L));
}
