struct Two { int x; alignas(16) int y; static int z; };
enum Code { one, two };
extern Two g; extern int& r; extern int& q;
template<class T> alignas(T) T shared{};
unsigned long binding() { auto [x, y] = g; return __alignof__(x); }
unsigned long reference() { return __alignof__(r); }
unsigned long static_member() { return __alignof__(g.z) + __alignof__(Two::z); }
unsigned long specialization() { return __alignof__(shared<int>); }
unsigned long expression(int* p) { return __alignof__(*p) + __alignof__(p[1]); }
unsigned long enumerator() { return __alignof__(one); }
unsigned long same() { auto [x, y] = g; int& l = x; return __alignof__(y) + __alignof__(l) + __alignof__(g.y) + __alignof__(shared<long>) + __alignof__(two); }
