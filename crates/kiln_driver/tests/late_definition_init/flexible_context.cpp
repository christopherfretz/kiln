// A structure whose initializer list gives elements to its flexible array member has no value in clang's
// evaluator: members and elements are folded outside a constant context. A union has one, and so has a structure
// without elements.
constexpr int ice() { return __builtin_is_constant_evaluated() ? 100 : 0; }
int run() { return 9; }
struct X { int n; int e[]; };
struct Z { int n; double d[]; };
union U { char a[]; int b[]; };
X plain{ice(), {ice()}};
X member{(1.0 / 0.0 > 0) + ice(), {ice()}};
X element{ice(), {(1.0 / 0.0 > 0) + ice(), ice()}};
X context{ice() ? run() : 5, {ice()}};
X context_element{ice(), {ice() ? run() : 5}};
Z floating{ice(), {1.0 / 0.0 + ice()}};
X empty{ice(), {}};
X alone{ice()};
extern const X constant;
const X constant{ice(), {ice()}};
template <int N> X instance{N + ice(), {N + ice()}};
U whole{.b = {ice(), ice()}};
U noted{.b = {ice(), (1.0 / 0.0 > 0) + ice()}};
int local() {
  static const X l{ice(), {ice()}};
  static X m{1 + ice(), {2 + ice()}};
  return l.n + l.e[0] + m.n + m.e[0];
}
int main() {
  return (plain.n + plain.e[0] + member.n + member.e[0] + element.e[0] + element.e[1] + context.n + context.e[0] +
          context_element.n + context_element.e[0] + floating.n + empty.n + alone.n + constant.n + constant.e[0] +
          instance<3>.n + instance<3>.e[0] + whole.b[0] + whole.b[1] + noted.b[0] + noted.b[1] + local()) % 251;
}
