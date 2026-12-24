// A reference whose initializer divides by zero is folded again outside a constant context, too; only one
// bound to a temporary of its own initializer has no value there.
constexpr int ice() { return __builtin_is_constant_evaluated() ? 1 : 0; }
struct F { double d = 1.0 / 0.0; int n = 1 + ice(); };
struct G { int n; };
extern constexpr int arr[3] = {3, 4, 50};
extern constexpr G given = {7};
constexpr const int &pick(double x) { return arr[x / 0.0 > 0]; }
constexpr const G &same(double, const G &g) { return g; }
const int &to_element = pick(1);
const int &folded = arr[(1.0 / 0.0 > 0) + ice()];
const G &to_object = same(1.0 / 0.0, given);
const int &to_member = same(1.0 / 0.0, given).n;
thread_local const int &per_thread = pick(1);
const int (&whole)[3] = *(1.0 / 0.0 > 0 ? &arr : nullptr);
const F &temporary = F();
const int &of_temporary = F().n;
inline int local() { static const int &l = pick(1); return l; }
template <int N> int instance() { static const int &i = pick(N); return i; }
template <int N> struct M { static const int &m; };
template <int N> const int &M<N>::m = pick(N);
int main() {
  return to_element + folded + to_object.n + to_member + per_thread + whole[0] + temporary.n + of_temporary + local() + instance<1>() +
         M<1>::m;
}
