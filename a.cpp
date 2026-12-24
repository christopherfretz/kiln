#include "f.h"
std::function<int()> make_a(int i) { return make(i); }
int use_a(const std::function<int()> &f) { std::function<int()> g = f, h; h = g; return g() + h(); }
