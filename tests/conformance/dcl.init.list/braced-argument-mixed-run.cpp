// [class.temporary]/4: the immediate call has no runtime binding. Bind
// it in either arm, and through a cast over an immediate conversion.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang omits the destructor for the two immediate arms
//@ stdout: 1/1 1/1 1/1 1/1 1/1
extern "C" int printf(const char *, ...);
int destroyed;
struct Q {
  int v;
  constexpr Q(int x) : v(x) {}
  constexpr ~Q() { if (!__builtin_is_constant_evaluated()) ++destroyed; }
};
consteval Q make(int x) { return Q(x); }
struct QC { int v; consteval operator Q() const { return Q(v); } };
Q rt(int x) { return Q(x); }
int value(Q x) { return x.v; }
#define CHECK(X, SEP) { destroyed = 0; int v = X; printf("%d/%d" SEP, v, destroyed); }
int main(int i, char **) {
  CHECK(value({i ? make(1) : rt(2)}), " ")
  CHECK(value({!i ? rt(2) : make(1)}), " ")
  CHECK(value({static_cast<Q>(QC{1})}), " ")
  CHECK(value({Q(QC{1})}), " ")
  CHECK(value({i ? QC{1} : make(2)}), "\n")
}
