// [dcl.enum]/8: an enum's fixed integer base does not carry the
// alignment of the typedef naming it. An enum's own alignment still
// controls its layout.
typedef int EA [[gnu::aligned(16)]];
enum E : EA { e0, e1 };
struct K { E e; char z; };
K global;
E values[2] = { e0, e1 };
char last(const K& k) { return k.z; }
unsigned layout() { return (sizeof(K) << 8) | alignof(K); }
