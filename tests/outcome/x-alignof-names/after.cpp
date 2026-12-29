struct Two { int x; alignas(16) int y; static int z; };
enum Code { one, two };
extern Two g; extern int& r; extern int& q;
template<class T> alignas(T) T shared{};
unsigned long binding() { auto [x, y] = g; return __alignof__(y); }
unsigned long reference() { return __alignof__(q); }
unsigned long static_member() { return __alignof__(g.z) + __alignof__(Two::x); }
unsigned long specialization() { return __alignof__(shared<char>); }
unsigned long expression(int* p) { return __alignof__(*p) + __alignof__(g.x); }
unsigned long enumerator() { return __alignof__(two); }
unsigned long same() { auto [x, y] = g; int& l = x; return __alignof__(y) + __alignof__(l) + __alignof__(g.y) + __alignof__(shared<long>) + __alignof__(two); }
