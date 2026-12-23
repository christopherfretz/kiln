using info = decltype(^^int);
int ov(int); int ov(long);
constexpr info a1 = ^^ov;
int c1 = ov(1);
int (*c2)(long) = &ov;
