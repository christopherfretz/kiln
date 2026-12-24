// args: -std=c++26
// expect: fact k dynamic
int run() { return 7; }
extern const int v;
static const int m = v + 1;
#pragma GCC diagnostic warning "-Winvalid-static-assert-message"
struct M {
  constexpr int size() const { return 1; }
  constexpr const char *data() const { return m ? "x" : "y"; }
};
static_assert(true, M{});
extern const int v = 4;
int k = __builtin_constant_p(m) ? 6 : run();
int main() { return k; }
