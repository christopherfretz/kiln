static int bias(int v) { return v + 1; }
namespace { int scale(int v) { return v * 2; } }

int run(int v) {
  auto step = [](int x) { return bias(x); };
  return scale(step(v));
}
