// Outside such a conditional they are not, whatever came before.
constexpr double divide(double z) { return 1.0 / z; }
constexpr int a = __builtin_constant_p(1) + (1.0 / 0.0 > 0);
constexpr int b = (__builtin_constant_p(1) ? 1.0 / 0.0 > 0 : 2) + (1.0 / 0.0 > 0);
constexpr int c = (__builtin_constant_p(1) ? divide(0) > 0 : 2) + (divide(0) > 0);
constexpr int d = __builtin_constant_p(divide(0)) + (divide(0) > 0);
