struct L { double v; constexpr L(double x) : v(x) {} };
const L &r = L(1.0 / 0.0);
const double &d = 1.0 / 0.0;
int main() { return r.v > 0 && d > 0 ? 3 : 4; }
