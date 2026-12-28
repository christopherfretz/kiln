// Not constant-initialized, so not in a read-only section.
#define RO(s) __attribute__((section(s)))
extern const double dx, dy, dz;
RO("a") const double dx = 1.0 / 0.0;
RO("a") const double dy = 1.0;
struct S { double d; int n; constexpr S(double d) : d(d), n(1) {} };
extern const S sx, sy;
RO("b") const S sx(1.0 / 0.0);
RO("b") const S sy(1.0);
RO("c") double wx = 1.0;
RO("c") const double dz = 1.0 / 0.0;
int main() { }
