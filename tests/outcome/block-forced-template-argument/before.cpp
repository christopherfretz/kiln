template<class T = decltype([] { struct L { __attribute__((used)) static int k() { return 1; } }; })> struct D {};
D<> d;
