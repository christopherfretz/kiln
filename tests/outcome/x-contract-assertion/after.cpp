#line 1 "unit.cpp"
#define CHECK(x) contract_assert(x)
namespace app { int f(); int g() { return 1; } }
int same_line(int v) { contract_assert(app::g() == v); return v; }

int moved(int v) { contract_assert(v > 0); return v; }
