// Each group of variables is named in one expression (or one body) of a
// generic lambda called in a discarded statement, numbered in the order they
// are written.
extern "C" int printf(const char *, ...);
int order[128], n;
int start(int i) { return order[n++] = i; }
template <int N> int v = start(N);
template <int N> struct Member {
  static int m;
};
template <int N> int Member<N>::m = start(N);
namespace std {
class type_info;
}
struct Three {
  int a, b, c;
};
inline int three(int a, int b, int c) { return a + b + c; }
template <int N> int late() { return v<N>; }
template <int *A, int *B> int sum() { return *A + *B; }

int discarded() {
  if constexpr (false) {
    [](auto) { return v<1> + v<2> + v<3>; }(0);
    [](auto) { return v<11> - (v<12> - v<13>); }(0);
    [](auto) { return v<21> = 0, v<22> = 0, v<23>; }(0);
    [](auto) { return three(v<31>, three(v<32>, v<33>, v<34>), v<35>); }(0);
    [](auto) { return v<41> ? v<42> : v<43>; }(0);
    [](auto) { return Three{v<51>, v<52>, v<53>}.b; }(0);
    [](auto) { return [a = v<61> + v<62>, &b = v<63>] { return a + b; }(); }(0);
    [](auto) { return Member<71>::m + Member<72>::m + v<73>; }(0);
    // What a function names starts after the variables written before it.
    [](auto) { return v<81> + v<82> + late<83>(); }(0);
    [](auto) { return sum<&v<91>, &v<92>>() + v<93>; }(0);
    [](auto x) { return v<101> + x + (v<102> + v<103>); }(0);
    [](auto) {
      int a = v<111>, b = v<112>;
      return [](auto) { return v<113> + v<114>; }(a + b);
    }(0);
    // A static member named through an object.
    [](auto) { return Member<121>().m + Member<122>().m + v<123>; }(0);
    // Unevaluated operands start nothing: v<N8> and v<N9>.
    [](auto) {
      return v<131> + (int)sizeof(v<138>) + noexcept(v<139>) + v<132>;
    }(0);
    [](auto) { return v<141> + (&typeid(v<148>) == nullptr) + v<142>; }(0);
    [](auto) { return v<151> + __is_lvalue_expr(v<158>) + v<152>; }(0);
    // A member function of a local class of the lambda.
    [](auto) {
      struct Local {
        int f() { return v<161> + v<162> + v<163>; }
      };
      return Local().f();
    }(0);
  }
  return 0;
}

int main() {
  int last[17] = {}, bad = 0;
  for (int i = 0; i < n; ++i) {
    int &l = last[order[i] / 10];
    if (order[i] % 10 != l + 1) {
      printf("%d after %d\n", order[i], order[i] / 10 * 10 + l);
      bad = 1;
    }
    l = order[i] % 10;
  }
  constexpr int count[17] = {3, 3, 3, 5, 3, 3, 3, 3, 3,
                             3, 3, 4, 3, 2, 2, 2, 3};
  for (int i = 0; i < 17; ++i)
    if (last[i] != count[i]) {
      printf("group %d: %d of %d\n", i, last[i], count[i]);
      bad = 1;
    }
  return bad;
}
