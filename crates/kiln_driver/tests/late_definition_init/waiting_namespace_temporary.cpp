// An initializer list whose element reads a temporary object or calls a
// lambda: an internal variable of a namespace is folded at its end. Outside
// a namespace it is emitted at its declaration, before `f` is defined.
namespace N {
constexpr int f();
}
struct Q {
  int q;
  constexpr int operator()() const { return q; }
};
struct P {
  int a, b;
};
static int outside[2] = {1, Q{N::f()}.q};
namespace N {
static int by_lambda[3] = {1, [q = f()] { return q; }()};
static int by_call[3] = {1, Q{f()}()};
static int by_member[3] = {1, Q{f()}.q};
static P by_class = {1, Q{f()}.q};
static P by_name = P{1, Q{f()}.q};
int external[2] = {1, Q{f()}.q};
constexpr int f() { return 3; }
}
int main() {
  return outside[1] + N::by_lambda[1] + N::by_call[1] + N::by_member[1] + N::by_class.b + N::by_name.b +
         N::external[1];
}
