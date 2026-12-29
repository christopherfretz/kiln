struct Holder { const int* p; };
extern int a; extern int b;
consteval Holder make() { return {&b}; }
Holder use() { return make(); }
