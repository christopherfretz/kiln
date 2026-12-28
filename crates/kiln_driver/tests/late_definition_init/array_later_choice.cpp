// An element chosen by a comma, by `?:`, or by both, is not read by a fold
// either, however the choice is written; an element of `b` in the other arm is.
// But the first operand of `x ?: y` is evaluated once, and its value used.
int peek();
int early = peek();
extern const int a[];
constexpr int b[] = {10, 20, 0};
auto comma = [x = (0, a[1])] { return x; };
auto chosen = [x = (true ? a[1] : a[2])] { return x; };
auto other = [x = (true ? b[1] : a[1])] { return x; };
auto mixed = [x = (false ? b[1] : a[1])] { return x; };
auto nested = [x = (true ? (0, false ? a[0] : a[1]) : b[0])] { return x; };
auto pointer = [x = *(true ? a + 1 : b + 1)] { return x; };
auto pointer_comma = [x = *(0, a + 1)] { return x; };
auto elvis = [x = (b[2] ?: a[1])] { return x; };
auto elvis_first = [x = (a[1] ?: b[1])] { return x; };
static int in_static = (0, a[1]);
const int in_const = false ? a[2] : a[1];
namespace N {
extern const int a[];
int v = (0, a[1]);
int w = true ? a[1] : a[2];
extern const int a[] = {3, 4, 5};
}
extern const int a[] = {3, 4, 5};
int peek() {
  return comma() + chosen() + mixed() + nested() + pointer() + pointer_comma() + elvis() + elvis_first() +
         *const_cast<const volatile int *>(&in_static) + *const_cast<const volatile int *>(&in_const) + N::v + N::w;
}
int main() { return early + peek() + other(); }
