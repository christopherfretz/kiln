struct D { double d; constexpr D(double z) : d(1.0 / z) {} constexpr ~D(); };
D g(0.0);
constexpr D::~D() {}
int main() { return g.d > 0 ? 5 : 6; }
