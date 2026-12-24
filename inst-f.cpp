struct S { friend int fb() __asm__("lab_b"); };
int k() { return fb(); }
template<class T> struct A { friend int fc(A) __asm__("lab_c"); };
int k2() { return fc(A<int>()); }
