struct F { template <class T> friend struct __attribute__((packed)) ::S; };
struct Holds { char a; S<short> s; int last; };
